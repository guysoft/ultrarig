# Black Box boot fault: draft report for fm1-emu

Not posted. Review before sending.

Title: M-VAVE Black Box (stock V17 / UltraRig): boot reaches the app, then
asserts through a NULL read and software-resets

## Setup

- `fm1-emu` at `59842cab93571ad73a763165e5e730c0c946f928`, probe in
  `crates/fm1-soc/examples/blackbox_probe.rs` (from
  https://github.com/guysoft/ultrarig/tree/blackbox-browser-probe/blackbox-probe).
- Flash: the stock `BlackBox_017` package's raw flash,
  `sha256 fa8e38dadf871c162e51b89d89a36d0117d93adca413a86516ad3f4dbaba9382`.
- App: UltraRig alpha 14.1 for Black Box, `a141pub_bb_app.bin` from the official
  Linux archive, `sha256 952706b2efbd10438bb45f3e5e1a3264fef2c031c29465ddcd015da86daf4684`.
  Overlaid at flash `0x4000` with `Machine::from_stock`, `sfc: true`, `mhz: 396`.
  The same fault happens with the stock V17 app alone, at ~149 ms.
- Board: `Board::of_identity("BlackBox_017")` returns `Fm1`, so the FM-1 pin
  model is used throughout.

## Symptom

Both cores start (cpu1 entry `0x020001b8`), `usr_app_task` is registered, but
the chip software-resets every ~8.5 ms and never draws an LCD frame or processes
audio.

`FM1_GUARD_TRACE=1` shows two trips before every reset:

```
guard trip bit 4 (DBG_EN=0x3f0030)
guard trip bit 4 (DBG_EN=0x3f0030)
chip reset at step 71530895 (149 ms)
```

`FM1_NULL_TRACE=1` shows they are `0x0004` and `0x0000` reads. The handler at
`0x0200048e` scans `DBG_MSG`, finds it unclassifiable, and reaches `0x02000572`,
the P33 reset sequence.

The NULL read is a symptom of a message that was never filled in: at
`0x02082f02` the task loop calls the receive wrapper at `0x020672a8` until it
returns 13, then reads the type from the first word and traps when
`type - 0x4001 > 6`. The word is `0x000000ff` while the rest of the message is
still `0xa5a5a5a5`.

## Leading suspect

The unmodelled MMIO list right before the trap is dominated by the Bluetooth/RF
path: `0x14028` and `0x1402c` (RF-die SPI, ~5k accesses each), `0x3101c` (BBP
port, ~8k), `0x1405c`, plus `0x16a00`/`0x16a08`, `0x40200`, `0x40400`,
`0x40500`, `0x40438`, `0x41c00`, `0x100c0`, `0x10200`, `0x13400`, `0x13600`,
`0x13e04`, `0x16800`. I have not proven the BT stack is what leaves the message
unfilled.

## Questions

1. Is there known Black Box work (board model, audio ADC path, RF/BT stubs)?
   `disposition`'s Black Box firmware drives ALNK0 full duplex - CH0 TX and CH1
   RX at `0x12e14` - which the emulator does not model; is that on the roadmap?
2. Any idea what the `0xFF` message type is, or which queue that task reads?
3. For reference, this workload measures 47 M instructions/s interpreted and
   63 M/s with `jit: true`, against the ~792 M/s two cores at 396 MHz need.
   Is that in line with what you see on FM-1 firmware, or does the boot loop
   distort it?
