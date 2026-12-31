#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    twinlex_pdf::startup::run();
}
