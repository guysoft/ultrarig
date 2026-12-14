//! Native bring-up probe for a future browser emulator. No firmware is bundled.
//!
//! Boots a Black Box app area image in place of the stock package's own app: the flash keeps the
//! image scrambled the way the SFC expects it, the XIP window gets the decrypted copy, and both
//! the boot parameters and the app area's end come from the package it sits in.
use fm1_soc::{
    fwsc::{flash_key, full_flash, raw_flash},
    machine::{Machine, Options},
    stock_from_package, XIP_FLASH_OFFSET,
};
use std::{collections::BTreeMap, env, fs, process::ExitCode};

/// Run `steps` instructions in slices so every requested reset reports where it came from.
fn run(machine: &mut Machine, steps: u64) {
    let mut resets = 0;
    let mut done = 0;
    let mut samples: BTreeMap<u32, usize> = BTreeMap::new();
    let mut dumped = false;
    let mut shot = 0u64;
    while done < steps {
        let slice = (steps - done).min(10_000);
        let run = machine.run(slice as u32);
        done += slice;
        *samples.entry(machine.cpu.pc).or_insert(0) += 1;
        if let Ok(every) = env::var("FM1_LCD_EVERY") {
            if let Ok(every) = every.parse::<u64>() {
                let now = machine.soc.periph.ms();
                if now / every > shot {
                    shot = now / every;
                    let path = format!("work/lcd_{:05}ms.bmp", now);
                    let _ =
                        fm1_soc::write_bmp(&path, &machine.soc.lcd.fb, machine.soc.lcd.inverted);
                }
            }
        }
        if machine.soc.resets != resets {
            resets = machine.soc.resets;
            eprintln!(
                "reset {resets} at {} ms, pc={:#010x}",
                machine.soc.periph.ms(),
                machine.cpu.pc
            );
        }
        if let Err(e) = run {
            eprintln!("run stopped: {e}");
            break;
        }
        if !dumped && (0x2090344..=0x209034a).contains(&machine.cpu.pc) {
            dumped = true;
            let sp = machine.cpu.sp;
            eprintln!(
                "late delay loop at {} ms, sp={sp:#010x}",
                machine.soc.periph.ms()
            );
            for k in 0..160u32 {
                let a = sp.wrapping_add(4 * k);
                let v = machine.soc.ram.read32(a.wrapping_sub(0x01c0_0000));
                if (0x02000000..0x03000000).contains(&v) {
                    eprintln!("  stack+{:#05x} {v:#010x}", 4 * k);
                }
            }
        }
    }
    let mut top: Vec<_> = samples.into_iter().collect();
    top.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
    for (pc, n) in top.into_iter().take(6) {
        eprintln!("sampled pc {pc:#010x}: {n}");
    }
}

fn probe(stock_path: &str, app_path: &str, steps: u64) -> Result<(), String> {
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
    // The package holds no data above the protected image: on a pedal the VM config, the BT
    // pairing area and the preset area carry factory contents, here they are erased (0xFF).
    stock.flash = full_flash(&raw_flash(&package)?, stock.flash.len());
    stock.flash[XIP_FLASH_OFFSET..XIP_FLASH_OFFSET + app.len()].copy_from_slice(&app);
    // The package carries no data above the protected image; a pedal's VM config, BT pairing
    // area and preset area hold factory contents. FM1_FILL_ABOVE=zero|ff rewrites from
    // FM1_FILL_FROM (default 0xA3000) so the app's first-run paths can be explored.
    if let Ok(fill) = env::var("FM1_FILL_ABOVE") {
        let byte = if fill == "zero" { 0x00 } else { 0xff };
        let from: usize = env::var("FM1_FILL_FROM")
            .ok()
            .and_then(|v| usize::from_str_radix(v.trim_start_matches("0x"), 16).ok())
            .unwrap_or(0xa3000);
        let to: usize = env::var("FM1_FILL_TO")
            .ok()
            .and_then(|v| usize::from_str_radix(v.trim_start_matches("0x"), 16).ok())
            .unwrap_or(stock.flash.len());
        for b in &mut stock.flash[from..to] {
            *b = byte;
        }
    }
    stock.flash[XIP_FLASH_OFFSET..XIP_FLASH_OFFSET + app.len()].copy_from_slice(&app);
    // The XIP window shows the app area unscrambled (the SFC decrypts it on the fly).
    let key = flash_key(&stock.flash).unwrap_or(0);
    let mut plain = app.clone();
    let mut ks = key;
    for (i, b) in plain.iter_mut().enumerate() {
        if i % 32 == 0 {
            ks = key ^ ((i >> 2) as u16);
        }
        *b ^= ks as u8;
        ks = (ks << 1) ^ if ks & 0x8000 != 0 { 0x1021 } else { 0 };
    }
    // Boot on a flash chip another boot left behind (FM1_FLASH_IN), as a pedal does across
    // power cycles: the vendor config areas get written on the first run and read on the next.
    if let Ok(inp) = env::var("FM1_FLASH_IN") {
        let prev = fs::read(&inp).map_err(|e| format!("{inp}: {e}"))?;
        if prev.len() == stock.flash.len() {
            stock.flash.copy_from_slice(&prev);
        }
    }
    stock.xip = plain;
    stock.app_end = XIP_FLASH_OFFSET + app.len();
    let mut machine = Machine::from_stock(
        stock,
        &Options {
            jit: env::var("FM1_JIT").map(|v| v != "0").unwrap_or(true),
            ram_size: env::var("FM1_RAM")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(1 << 20),
            skip_idle: env::var("FM1_SKIP_IDLE").map(|v| v != "0").unwrap_or(true),
            mhz: 396,
            ..Options::default()
        },
    );
    // The Black Box reads its footswitches from an ADC ladder (channel 9), the knob from 10 and
    // the battery from 8; the emulator's FM-1 defaults are mid-scale, which can look like a held
    // switch. FM1_ADC_CH9 / FM1_ADC_CH10 set them.
    for (var, ch) in [
        ("FM1_ADC_CH9", 9usize),
        ("FM1_ADC_CH10", 10),
        ("FM1_ADC_CH8", 8),
    ] {
        if let Ok(v) = env::var(var) {
            if let Ok(v) = v.parse::<u16>() {
                machine.soc.periph.adc_value[ch] = v;
            }
        }
    }
    // The guitar input: what the capture channel (0x12E14) reads. FM1_AUDIO_IN_TONE=<hz>.
    if let Ok(hz) = env::var("FM1_AUDIO_IN_TONE") {
        if let Ok(hz) = hz.parse::<f64>() {
            machine.soc.periph.tone_hz = Some(hz);
            eprintln!("capture tone {hz} Hz");
        }
    }
    if env::var_os("FM1_USB").is_some() {
        let hz = machine.soc.periph.hz;
        machine.soc.usb.plug(hz);
        eprintln!("usb host plugged in");
    }
    run(&mut machine, steps);
    let soc = &machine.soc;
    eprintln!(
        "time_ms={} cpu0={:#010x} cpu1={:?} resets={} audio_halves={} audio_captures={} lcd_frames={}",
        soc.periph.ms(),
        machine.cpu.pc,
        machine.cpu1.as_ref().map(|cpu| format!("{:#010x}", cpu.pc)),
        soc.resets,
        soc.periph.audio_halves,
        soc.periph.audio_captures,
        soc.lcd.frames,
    );
    if let Ok(spec) = env::var("FM1_DUMP") {
        let (a, n) = spec.split_once(':').ok_or("FM1_DUMP wants addr:len")?;
        let a = u32::from_str_radix(a.trim_start_matches("0x"), 16).map_err(|e| e.to_string())?;
        let n: u32 = usize::from_str_radix(n.trim_start_matches("0x"), 16)
            .map_err(|e| e.to_string())? as u32;
        let mut o = 0;
        while o < n {
            let words: Vec<String> = (0..4)
                .map(|k| {
                    format!(
                        "{:08x}",
                        soc.ram
                            .read32(a.wrapping_sub(0x01c0_0000).wrapping_add(o + 4 * k))
                    )
                })
                .collect();
            let text: String = (0..16)
                .map(|k| {
                    let b = soc
                        .ram
                        .read8(a.wrapping_sub(0x01c0_0000).wrapping_add(o + k) as u32);
                    if (0x20..0x7f).contains(&b) {
                        b as char
                    } else {
                        '.'
                    }
                })
                .collect();
            eprintln!("{:#010x} {} {text}", a + o, words.join(" "));
            o += 16;
        }
    }
    if let Ok(out) = env::var("FM1_LCD_BMP") {
        fm1_soc::write_bmp(&out, &soc.lcd.fb, soc.lcd.inverted)
            .map_err(|e| format!("{out}: {e}"))?;
        eprintln!("lcd written to {out}");
    }
    if env::var_os("FM1_RAM_STRINGS").is_some() {
        let ram: Vec<u8> = (0..soc.ram.len() as u32)
            .map(|i| soc.ram.read8(i))
            .collect();
        let mut run = String::new();
        let mut at = 0usize;
        let mut seen = std::collections::BTreeSet::new();
        for (i, &b) in ram.iter().enumerate() {
            if (0x20..0x7f).contains(&b) {
                if run.is_empty() {
                    at = i;
                }
                run.push(b as char);
            } else {
                if run.len() >= 8 && seen.insert(run.clone()) {
                    eprintln!("ram {:#08x}: {run:?}", at);
                }
                run.clear();
            }
        }
    }
    if let Ok(out) = env::var("FM1_FLASH_OUT") {
        fs::write(&out, &soc.flash.mem).map_err(|e| format!("{out}: {e}"))?;
        eprintln!("flash written to {out}");
    }
    if let Ok(log) = fm1_soc::CALL_LOG.lock() {
        for (pc, r0, r1, r2, ra) in log.iter().take(40) {
            eprintln!("call {pc:#010x} from {ra:#010x} r0={r0:#010x} r1={r1:#010x} r2={r2:#010x}");
        }
        eprintln!("call log entries: {}", log.len());
    }
    if fm1_soc::WATCH_HIT.load(std::sync::atomic::Ordering::Relaxed) {
        let r: Vec<String> = (0..6)
            .map(|i| {
                format!(
                    "{:#010x}",
                    fm1_soc::WATCH_REGS[i].load(std::sync::atomic::Ordering::Relaxed)
                )
            })
            .collect();
        eprintln!("watch pc hit: r0..r4={} sp={}", r[..5].join(" "), r[5]);
    }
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
    for ((addr, is_write), count) in accesses.into_iter().take(10) {
        eprintln!(
            "unmodeled {} at {addr:#010x}: {count}",
            if is_write { "write" } else { "read" }
        );
    }
    if soc.resets != 0 || soc.periph.audio_halves == 0 {
        return Err("did not reach stable audio processing".into());
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args().collect();
    if let [_, stock, app, steps] = args.as_slice() {
        let steps = match steps.parse() {
            Ok(n) => n,
            Err(e) => {
                eprintln!("bad step count: {e}");
                return ExitCode::from(2);
            }
        };
        return match probe(stock, app, steps) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }
    eprintln!("usage: blackbox_probe STOCK_017.fwsc a141pub_bb_app.bin STEPS");
    ExitCode::from(2)
}
