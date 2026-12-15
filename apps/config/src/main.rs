//! The `clyops-config` program (spec/SPEC.md section 17).

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(clyops_config::main(&args));
}
