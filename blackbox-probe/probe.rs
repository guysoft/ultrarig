//! Native bring-up probe for a future browser emulator. No firmware is bundled.
use fm1_soc::{
    fwsc::{full_flash, raw_flash},
    machine::{Machine, Options},
    stock_from_package, XIP_FLASH_OFFSET,
};
use std::{collections::BTreeMap, env, fs, process::ExitCode};

fn probe(stock_path: &str, app_path: &str) -> Result<(), String> {
    let read = |path| fs::read(path).map_err(|e| format!("{path}: {e}"));
    let package = read(stock_path)?;
    let mut stock = stock_from_package(&package, None)?;
    if stock.identity != "BlackBox_017" || stock.key != 0x980f {
        return Err("expected the stock BlackBox_017 update package".into());
    }
    let app = read(app_path)?;
    if app.len() != 0xaa000 || !app.starts_with(&[0xbc, 0xa1, 0x16, 0xc3]) {
        return Err("expected the alpha14.1 Black Box 016/017/019/020 app image".into());
    }
    let end = XIP_FLASH_OFFSET + app.len();
    // Use the actual donor flash, without the FM-1 synthesizer's default patches.
    stock.flash = full_flash(&raw_flash(&package)?, stock.flash.len());
    stock.flash[XIP_FLASH_OFFSET..end].copy_from_slice(&app);
    stock.xip.resize(app.len(), 0);
    stock.app_end = end;
    let mut machine = Machine::from_stock(
        stock,
        &Options {
            sfc: true,
            jit: true,
            skip_idle: false,
            mhz: 396,
            ..Options::default()
        },
    );
    // Run in slices so each requested reset reports where it came from.
    let mut resets = 0;
    for _ in 0..40 {
        let run = machine.run(5_000_000);
        if machine.soc.resets != resets {
            resets = machine.soc.resets;
            eprintln!(
                "reset {resets} at {} ms, pc={:#010x}",
                machine.soc.periph.ms(),
                machine.cpu.pc
            );
        }
        if run.is_err() {
            break;
        }
    }
    let soc = &machine.soc;
    eprintln!(
        "time_ms={} cpu0={:#010x} cpu1={:?} resets={} audio_halves={} lcd_frames={}",
        soc.periph.ms(),
        machine.cpu.pc,
        machine.cpu1.as_ref().map(|cpu| format!("{:#010x}", cpu.pc)),
        soc.resets,
        soc.periph.audio_halves,
        soc.lcd.frames,
    );
    let console = soc.console_string();
    for line in console
        .lines()
        .rev()
        .take(8)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        eprintln!("guest: {line:?}");
    }
    let mut counts = BTreeMap::new();
    for access in soc.unknown_accesses() {
        *counts
            .entry((access.addr, access.is_write))
            .or_insert(0usize) += 1;
    }
    let mut accesses: Vec<_> = counts.into_iter().collect();
    accesses.sort_by_key(|&(_, count)| std::cmp::Reverse(count));
    for ((addr, is_write), count) in accesses.into_iter().take(8) {
        eprintln!(
            "unmodeled {} at {addr:#010x}: {count}",
            if is_write { "write" } else { "read" }
        );
    }
    // A firmware log or panic record, if the guest left one in RAM.
    let mut seen = std::collections::BTreeSet::new();
    let ram: Vec<u8> = (0..soc.ram.len() as u32)
        .map(|i| soc.ram.read8(i))
        .collect();
    let mut run = String::new();
    let mut at = 0usize;
    let mut found = Vec::new();
    for (i, &b) in ram.iter().enumerate() {
        if (0x20..0x7f).contains(&b) {
            if run.is_empty() {
                at = i;
            }
            run.push(b as char);
        } else {
            if run.len() >= 10 && seen.insert(run.clone()) {
                found.push((at, run.clone()));
            }
            run.clear();
        }
    }
    for (at, text) in found
        .iter()
        .rev()
        .take(25)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        eprintln!("ram {at:#08x}: {text:?}");
    }
    if soc.resets != 0 || soc.periph.audio_halves == 0 {
        return Err("did not reach stable audio processing".into());
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args().collect();
    if let [_, stock, app] = args.as_slice() {
        return match probe(stock, app) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }
    eprintln!("usage: blackbox_probe STOCK_017.fwsc a141pub_bb_app.bin");
    ExitCode::from(2)
}
