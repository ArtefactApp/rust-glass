//! The showcase as a desktop program. See `lib.rs` for the flags.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    showcase::main_with_args(std::env::args().collect());
}
