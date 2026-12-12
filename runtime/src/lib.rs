mod compiler;
mod fps_printer;
mod lang;
mod render;
mod vm;

pub use compiler::ast::Program;
pub use compiler::{compile as compile_ast, compile_program};
pub use lang::{parse, Diagnostic};

use std::sync::{LazyLock, Mutex, MutexGuard};

use render::{Color, Scene};
use vm::executable::Executable;
use wasm_bindgen::prelude::*;
use js_sys::{Math, Uint8ClampedArray};
use fps_printer::FpsPrinter;

#[global_allocator]
static ALLOC: wee_alloc::WeeAlloc = wee_alloc::WeeAlloc::INIT;

static SCENE : LazyLock<Mutex<Scene>> = LazyLock::new(|| Mutex::new(Scene::new()));
static VM: LazyLock<Mutex<vm::VM>> = LazyLock::new(|| Mutex::new(vm::VM::new(Box::new(VMApi))));
static FPS_PRINTER: FpsPrinter = FpsPrinter::new();

fn get_scene() -> MutexGuard<'static, Scene> {
    SCENE.lock().unwrap()
}

fn get_vm() -> MutexGuard<'static, vm::VM> {
    VM.lock().unwrap()
}

struct VMApi;

impl vm::ExternalApi for VMApi {
    fn rand(&self, min: i32, max: i32) -> i32 {
        let value = Math::random() * (max - min) as f64 + min as f64;
        value.round() as i32
    }

    fn len(&self) -> usize {
        Scene::LIGHT_COUNT
    }

    fn get(&self, index: usize) -> (u8, u8, u8) {
        let color = get_scene().get_light_color(index);
        (color.red(), color.green(), color.blue())
    }

    fn set(&self, index: usize, color: (u8, u8, u8)) {
        let color = Color::from_rgb(color.0, color.1, color.2);
        get_scene().set_light_color(index, color);
    }
}

#[wasm_bindgen]
pub fn init() {
    console_error_panic_hook::set_once();
    wasm_logger::init(wasm_logger::Config::default());

    log::info!("init");

    FPS_PRINTER.init();

    // force init
    let _scene = get_scene();
    let _vm = get_vm();
}

#[wasm_bindgen]
pub fn compile(input: &str) -> Result<String, JsError> {
    compiler::compile(input).map_err(|e| JsError::from(&*e))
}

/// Compiles a program written in the textual language.
#[wasm_bindgen]
pub fn compile_source(source: &str) -> Result<String, JsError> {
    let program = lang::parse(source).map_err(|diagnostic| JsError::new(&diagnostic.to_string()))?;

    compiler::compile_program(program).map_err(|e| JsError::from(&*e))
}

/// The program as the parser read it. The block mirror draws from this, so it
/// is the program as written, before the compiler rewrites anything.
#[wasm_bindgen]
pub fn parse_source(source: &str) -> Result<String, JsError> {
    let program = lang::parse(source).map_err(|diagnostic| JsError::new(&diagnostic.to_string()))?;

    serde_json::to_string(&program).map_err(|error| JsError::new(&error.to_string()))
}

/// The first problem in the source as JSON, or nothing when it reads cleanly.
/// The editor uses this to underline without trying to compile.
#[wasm_bindgen]
pub fn diagnose_source(source: &str) -> Option<String> {
    match lang::parse(source) {
        Ok(_) => None,
        Err(diagnostic) => serde_json::to_string(&diagnostic).ok(),
    }
}

#[wasm_bindgen]
pub fn execute(input: &str) -> Result<(), JsError> {
    let exec = Executable::from_text(input).map_err(|e| JsError::from(&*e))?;
    get_vm().load_executable(exec);

    get_scene().reset();

    Ok(())
}

#[wasm_bindgen]
pub fn reset() {
    get_vm().reset();
    get_scene().reset();
}

#[wasm_bindgen]
pub fn running() -> bool {
    get_vm().running()
}

#[wasm_bindgen]
pub fn render() -> Uint8ClampedArray {
    FPS_PRINTER.tick();

    if get_vm().running() {
        get_vm().tick();

        if !get_vm().running() {
            // reset scene when program stops
            get_scene().reset();
        }
    }

    // do_scene(scene);
    get_scene().render();
    
    unsafe { 
        Uint8ClampedArray::view(render::frame::raw_buffer())
    }
}
/*
fn do_scene(scene: &mut Scene) {
    const BLUE: Color = Color::from_rgb(0, 0, 255);

    static mut LAST_TIME: wasm_timer::SystemTime = wasm_timer::SystemTime::UNIX_EPOCH;
    static mut LAST_INDEX: usize = 0;
    static mut INITIALIZED: bool = false;

    let last_time = unsafe { &mut LAST_TIME };
    let last_index = unsafe { &mut LAST_INDEX };
    let initialized = unsafe { &mut INITIALIZED };

    if !*initialized {
        *initialized = true;

        for i in 0..Scene::LIGHT_COUNT {
            scene.set_light_color(i, BLUE);
        }
    }

    let now = wasm_timer::SystemTime::now();
    if now > last_time.checked_add(Duration::from_millis(20)).unwrap() {
        *last_time = now;

       
        scene.set_light_color(*last_index, BLUE);
        *last_index = (*last_index + 1) % Scene::LIGHT_COUNT;
        scene.set_light_color(*last_index, Color::WHITE);
    }
}
*/