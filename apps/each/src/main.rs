//! The `clyops-each` program (spec/SPEC.md section 16).

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(clyops_each::main("clyops-each", &args, &clyops_each::Programs));
}
