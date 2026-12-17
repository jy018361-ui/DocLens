#![windows_subsystem = "windows"]
mod agent;
mod app;
mod cpu;
mod document;
mod formats;
mod ocr;
mod tools;
mod tuning;
mod update;
mod work;
fn main() {
    if !update::startup() {
        app::run()
    }
}
mod install;
