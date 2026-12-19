use tla_flat::{Compiled, Engine};
use tla_jit::Jit;

#[global_allocator]
static ALLOCATOR: tla_cli::allocator::Counting = tla_cli::allocator::Counting;

fn jit_engine(compiled: Compiled) -> Result<Box<dyn Engine>, String> {
    Jit::new(compiled).map(|jit| Box::new(jit) as Box<dyn Engine>)
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn metal_engine(compiled: Compiled) -> Result<Box<dyn Engine>, String> {
    tla_metal::Metal::new(compiled).map(|metal| Box::new(metal) as Box<dyn Engine>)
}

fn main() {
    tla_cli::install_engine(jit_engine);
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    if tla_metal::available() {
        tla_cli::install_metal_engine(metal_engine);
    }
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let code = tla_cli::run(args);
    std::process::exit(code);
}
