//! Disassemble bytes that are not at the XIP base (RAM code a firmware copied or built).
//! `ramdis ADDR HEXBYTES` decodes from ADDR, printing as fm1-emu's `--list` does.
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let (Some(addr), Some(hex)) = (args.get(1), args.get(2)) else {
        eprintln!("usage: ramdis ADDR HEXBYTES");
        return ExitCode::from(2);
    };
    let Ok(mut pc) = u32::from_str_radix(addr.trim_start_matches("0x"), 16) else {
        eprintln!("bad address");
        return ExitCode::from(2);
    };
    let clean: String = hex.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    let bytes: Vec<u8> = (0..clean.len() / 2)
        .filter_map(|i| u8::from_str_radix(&clean[2 * i..2 * i + 2], 16).ok())
        .collect();
    let base = pc;
    while (pc - base) as usize + 2 <= bytes.len() {
        let o = (pc - base) as usize;
        let mut win = 0u64;
        for k in 0..6 {
            win |= (*bytes.get(o + k).unwrap_or(&0) as u64) << (8 * k);
        }
        match fm1_isa::decode_win(win, pc) {
            Ok(insn) => {
                let n = insn.entry.len as usize;
                let bs: Vec<String> = (0..n).map(|k| format!("{:02x}", (win >> (8 * k)) & 0xff)).collect();
                let vals: Vec<String> = insn.entry.slots.iter().map(|sl| sl.value(win).to_string()).collect();
                let d = fm1_core::describe(win, pc).unwrap_or_default();
                println!("{pc:08x}  {:<18} {:<34} [{}]  {d}", bs.join(" "), insn.entry.syntax, vals.join(", "));
                pc += n as u32;
            }
            Err(_) => {
                println!("{pc:08x}  {:02x} {:02x}               ?", win & 0xff, (win >> 8) & 0xff);
                pc += 2;
            }
        }
    }
    ExitCode::SUCCESS
}
