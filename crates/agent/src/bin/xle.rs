fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (code, out, err) = xle_agent::cli::run(&args, &mut std::io::stdin());
    print!("{out}");
    eprint!("{err}");
    std::process::exit(code);
}
