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
            mhz: 396,
            ..Options::default()
        },
    );
    let run = machine.run(100_000_000);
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
    run?;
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
