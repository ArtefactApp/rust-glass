//! GPU time on Macs whose GPU has no timestamp queries: Intel and AMD. An empty
//! command buffer that waits for the frame before, and one that waits for the
//! frame itself, tell how long the frame took.

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandQueue, MTLDevice, MTLEvent, MTLSharedEvent,
};
use wgpu::hal::api::Metal;

type Mark = Retained<ProtocolObject<dyn MTLCommandBuffer>>;

/// Times one frame at a time.
#[derive(Default)]
pub struct FrameTimer {
    /// Reaches `frame` once the GPU finished that frame.
    done: Option<Retained<ProtocolObject<dyn MTLSharedEvent>>>,
    frame: u64,
    start: Option<Mark>,
    /// The mark after the frame, and whether the frame was large.
    end: Option<(Mark, bool)>,
}

impl FrameTimer {
    /// Call right before each part of a frame is submitted. The frame ends with
    /// the `last` one.
    pub fn before_submit(&mut self, queue: &wgpu::Queue, last: bool) {
        // SAFETY: nothing of wgpu's is destroyed or changed.
        let Some(queue) = (unsafe { queue.as_hal::<Metal>() }) else { return };
        if self.done.is_none() {
            self.done = queue.as_raw().device().newSharedEvent();
        }
        let Some(done) = &self.done else { return };
        if self.start.is_none() {
            self.start = mark(queue.as_raw(), done, self.frame);
        }
        if last {
            self.frame += 1;
            queue.add_signal_event(done.clone(), self.frame);
        }
    }

    /// Call right after the last part is submitted. `large` comes back with the
    /// time of the frame.
    pub fn after_submit(&mut self, queue: &wgpu::Queue, large: bool) {
        // SAFETY: as above.
        let Some(queue) = (unsafe { queue.as_hal::<Metal>() }) else { return };
        let Some(done) = &self.done else { return };
        if self.start.is_some() && self.end.is_none() {
            self.end = mark(queue.as_raw(), done, self.frame).map(|m| (m, large));
            if self.end.is_none() {
                self.start = None;
            }
        }
    }

    /// The time of a finished frame in milliseconds, once.
    pub fn take(&mut self) -> Option<(f32, bool)> {
        let status = self.end.as_ref()?.0.status();
        if !matches!(status, MTLCommandBufferStatus::Completed | MTLCommandBufferStatus::Error) {
            return None;
        }
        let (start, (end, large)) = (self.start.take()?, self.end.take()?);
        // The wait ends with the kernel's part. The GPU times of a command buffer
        // without work do not include it. Zero when Metal could not run the mark.
        let (from, to) = (start.kernelEndTime(), end.kernelEndTime());
        (from > 0.0 && to >= from).then_some((((to - from) * 1000.0) as f32, large))
    }
}

/// Commits an empty command buffer that runs once `frame` is finished.
fn mark(
    queue: &ProtocolObject<dyn MTLCommandQueue>,
    done: &ProtocolObject<dyn MTLSharedEvent>,
    frame: u64,
) -> Option<Mark> {
    let buffer = queue.commandBuffer()?;
    let event: &ProtocolObject<dyn MTLEvent> = done.as_ref();
    buffer.encodeWaitForEvent_value(event, frame);
    buffer.commit();
    Some(buffer)
}
