mod compiler;
mod fps_printer;
mod lang;
mod render;
mod vm;

pub use compiler::ast::Program;
pub use compiler::{compile as compile_ast, compile_for_stepping, compile_program, Stepping};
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

/// What the stepper needs to say where the program is. Empty while the
/// program is just running.
static STEP_MODE: LazyLock<Mutex<Option<StepMode>>> = LazyLock::new(|| Mutex::new(None));

/// Instructions one line may take before the stepper gives up on it, which
/// stops a runaway loop from locking the page.
const STEPS_PER_LINE: usize = 10_000;

struct StepMode {
    lines: Vec<(usize, u32)>,
    variables: Vec<String>,
    assignments: Vec<(u32, String)>,
    /// What the variables held before the last instruction. A program that
    /// ends takes its machine with it, and the last thing she looked at is
    /// the one thing worth keeping.
    held: Vec<i32>,
}

impl StepMode {
    /// What the variables hold, or held just before the program ended.
    fn values(&self) -> Vec<i32> {
        let live = get_vm().locals();

        if live.is_empty() { self.held.clone() } else { live }
    }

    /// The line an instruction belongs to: the last mark at or before it.
    fn line_of(&self, index: usize) -> Option<u32> {
        self.lines
            .iter()
            .rev()
            .find(|(start, _)| *start <= index)
            .map(|(_, line)| *line)
    }
}

fn get_step_mode() -> MutexGuard<'static, Option<StepMode>> {
    STEP_MODE.lock().unwrap()
}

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

/// Compiles the text and holds it at its first line, ready to be stepped.
/// The render loop leaves the program alone while this is on.
#[wasm_bindgen]
pub fn start_stepping(source: &str) -> Result<(), JsError> {
    let program = lang::parse(source).map_err(|diagnostic| JsError::new(&diagnostic.to_string()))?;
    let stepping = compiler::compile_for_stepping(program).map_err(|e| JsError::from(&*e))?;

    let exec = Executable::from_text(&stepping.text).map_err(|e| JsError::from(&*e))?;

    get_vm().load_executable(exec);
    get_scene().reset();

    *get_step_mode() = Some(StepMode {
        lines: stepping.lines,
        variables: stepping.variables,
        assignments: stepping.assignments,
        held: get_vm().locals(),
    });

    Ok(())
}

#[wasm_bindgen]
pub fn stop_stepping() {
    *get_step_mode() = None;

    get_vm().reset();
    get_scene().reset();
}

#[wasm_bindgen]
pub fn stepping() -> bool {
    get_step_mode().is_some()
}

/// The line about to run, or nothing once the program has ended.
#[wasm_bindgen]
pub fn current_line() -> Option<u32> {
    let mode = get_step_mode();
    let mode = mode.as_ref()?;

    mode.line_of(get_vm().instruction_index()?)
}

/// Runs until the program reaches a different line, and says which. A sleep
/// is reported rather than waited out: stepping sets its own pace.
#[wasm_bindgen]
pub fn step_line() -> Option<u32> {
    let started_on = current_line();

    for _ in 0..STEPS_PER_LINE {
        remember_values();

        if !get_vm().step() {
            return None;
        }

        get_vm().wake();

        let line = current_line();

        if line != started_on {
            return line;
        }
    }

    current_line()
}

/// Keeps what the variables hold, so the end of the program does not wipe
/// the panel she is reading.
fn remember_values() {
    let values = get_vm().locals();

    if values.is_empty() {
        return;
    }

    if let Some(mode) = get_step_mode().as_mut() {
        mode.held = values;
    }
}

/// The variables and what they hold, in the order the program names them.
/// The compiler's own temporaries are left out.
#[wasm_bindgen]
pub fn locals() -> String {
    let mode = get_step_mode();

    let Some(mode) = mode.as_ref() else {
        return "[]".into();
    };

    let values = mode.values();

    let named: Vec<_> = mode
        .variables
        .iter()
        .enumerate()
        .filter(|(_, name)| !name.starts_with("$$"))
        .map(|(index, name)| {
            serde_json::json!({ "name": name, "value": values.get(index).copied().unwrap_or(0) })
        })
        .collect();

    serde_json::to_string(&named).unwrap_or_else(|_| "[]".into())
}

/// For each line that sets a variable, the variable and what it holds now.
#[wasm_bindgen]
pub fn line_values() -> String {
    let mode = get_step_mode();

    let Some(mode) = mode.as_ref() else {
        return "[]".into();
    };

    let values = mode.values();

    let hints: Vec<_> = mode
        .assignments
        .iter()
        .filter_map(|(line, name)| {
            let index = mode.variables.iter().position(|known| known == name)?;

            Some(serde_json::json!({
                "line": line,
                "name": name,
                "value": values.get(index).copied().unwrap_or(0),
            }))
        })
        .collect();

    serde_json::to_string(&hints).unwrap_or_else(|_| "[]".into())
}

#[wasm_bindgen]
pub fn execute(input: &str) -> Result<(), JsError> {
    let exec = Executable::from_text(input).map_err(|e| JsError::from(&*e))?;

    *get_step_mode() = None;

    get_vm().load_executable(exec);
    get_scene().reset();

    Ok(())
}

#[wasm_bindgen]
pub fn reset() {
    *get_step_mode() = None;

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

    // While stepping, the program only moves when she asks it to.
    if get_vm().running() && !stepping() {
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