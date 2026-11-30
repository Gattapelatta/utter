//! Throwaway: stands in for utter-agent. Reads all stdin, waits 500 ms, prints one JSON line.
use std::io::Read;
fn main() {
    let mut input = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut input);
    std::thread::sleep(std::time::Duration::from_millis(500));
    let hex: String = input.iter().map(|b| format!("{b:02x}")).collect();
    let args: Vec<String> = std::env::args().skip(1).collect();
    println!("{{\"stdin\":\"{hex}\",\"args\":\"{}\"}}", args.join("|"));
}
