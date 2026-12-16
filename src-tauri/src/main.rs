#![windows_subsystem = "windows"]
mod agent;
mod app;
mod document;
mod formats;
mod ocr;
mod tools;
mod work;
fn main() {
    app::run()
}
mod install;
