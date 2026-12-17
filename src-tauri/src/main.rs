#![windows_subsystem = "windows"]
mod agent;
mod app;
mod audit;
mod cpu;
mod document;
mod engine;
mod evidence;
mod formats;
mod ocr;
mod tools;
mod tuning;
mod update;
mod work;
fn main() {
    evidence::start();
    if !update::startup() {
        evidence::mark("待安装更新检查");
        app::run()
    }
}
mod install;
mod memory;
