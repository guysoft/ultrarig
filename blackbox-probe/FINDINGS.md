# Black Box bring-up findings (2026-12-14)

Status: the real UltraRig firmware boots far enough to create its tasks and initialise
flash, but never starts its audio engine or draws a usable screen. No demo is deployed.

## What runs

Emulator: [fm1-emu](https://github.com/joakimeriksson/fm1-emu) at `59842cab`,
plus local patches in `patches/` (the `--app` overlay, `FM1_*` trace switches).
No firmware is bundled; the app image is fetched from the official release.

| Input | SHA-256 |
|---|---|
| stock `BlackBox_017` `.fwsc` | `fa8e38dadf871c162e51b89d89a36d0117d93adca413a86516ad3f4dbaba9382` |
| UltraRig alpha 14.1 `a141pub_bb_app.bin` | `952706b2efbd10438bb45f3e5e1a3264fef2c031c29465ddcd015da86daf4684` |

The app area is written to flash scrambled at `0x4000`, the XIP window gets the decrypted
copy, `app_end` comes from the package's `PRCT` entry (`0xAE000`), entry `0x02000120`.

Evidence that the firmware really executes:

```
time_ms=179459 cpu0=0x01c00f4a cpu1=Some("0x0206c914") resets=1 audio_halves=0 lcd_frames=6
```

- both cores start and stay up (cpu1 entry `0x02000224`),
- the RTOS creates its tasks: `app_core`, `systimer`, `sys_timer`, `sys_event`, `tankg_ctl`,
  `tankg_audio`, `tankg_core1`, `btctrler` (read back from RAM as NUL-terminated strings),
- the app formats the blank preset area itself: it writes 12 bytes into each of the sectors
  `0xC0000..0xCE000` (page programs at `0xC0FF0`, `0xC0FFC`, `0xC1FF0`, ...),
- 180 s of emulated time pass without a fault loop.

## What does not run

- `0` ALNK register writes in 180 s: neither ALNK0 (`0x12E00`) nor ALNK1 (`0x15100`) is ever
  programmed, so no DMA half-buffer is ever produced (`audio_halves=0`).
- `0` SARADC conversions: the key ladder, the MASTER knob and the battery are never read.
- the LCD framebuffer is blank black after 6 transfers, and the emulator's display model
  reports `display_on=false`, so no UI is drawn.
- at the end cpu0 sits in the P33 helper feeding `WDT_CON` (`0x80`), i.e. the idle task: every
  task is blocked.

## Ruled out

| Hypothesis | Test | Result |
|---|---|---|
| Needs more RAM (heap at `0x01F00000`) | `FM1_RAM=2097152`, `4194304` | 2 MB identical; 4 MB breaks the boot loader |
| A footswitch reads as held (ADC ch 9) | `FM1_ADC_CH9=0`, `1023` | no change |
| Waiting for a USB host | plug the emulated controller | no change |
| Erased VM/BTIF/USR areas | fill above `0xA3000` with `0x00` | changes the failure point, does not start audio |
| Idle-loop skipping skews the boot | `skip_idle` on/off | no change |

## Speed

Measured on this workload, `jit: true`, `skip_idle: true`:

| Run | Emulated | Wall | Ratio |
|---|---|---|---|
| 150 M steps | 45.5 s | 9.7 s | 4.7x real time |
| 200 M steps | 75.9 s | 5.7 s | 13.3x real time |
| 400 M steps | 179.5 s | 14.1 s | 12.8x real time |

These ratios are flattering: the app spends them idling in calibrated delay loops, which
`skip_idle` fast-forwards. Nothing here has executed DSP, so the pedal's real workload
(two cores at 396 MHz, NAM A2 inference plus effects) is still unmeasured. For scale, the
emulator's published wasm figure for the FM-1 - one core at 240 MHz - is 0.53-1.62x real time.

## What is missing (2026-12-14, second pass)

The display now works. The Black Box panel takes **D/C on PB5** (low = command, high = data),
not the FM-1's PC8, and `Board::Blackbox` in `patches/` adds that. With it the panel decodes the
stock ST77xx init (`01 11 2a ... 2b ... b2 0c ... e0/e1 gamma`) instead of treating every byte
as a command:

| Run | `lcd_frames` | framebuffer |
|---|---|---|
| PC8 (FM-1 pin) | 6 | all black |
| PB5 (`Board::Blackbox`) | 62 | full 240x240 frame |

The frame it draws is:

```
SAFE MODE
Send a report from the app
```

So the firmware is not stuck in boot: it **crashes and reboots into safe mode**. `FM1_NULL_TRACE`
catches the reboot: a deliberate NULL read (`0x0004` then `0x0000`), the AXI-read guard
(`DBG_EN=0x3f0030`), CPU exception 1, and the P33 reset. The stack at that moment holds a
message word of `0x0000ff00` (event type `0xFF`) - the same shape as the stock V17 crash - and
a return address of `0x0206beb4` just after `call 0x01c00efa` into the RAM DSP library.

Filling the areas the update package leaves erased with zeros moves the reboot:

| Area zeroed | First reboot |
|---|---|
| none (package as shipped) | 292 ms |
| BTIF only (`0xBE000..0xBF000`) | 292 ms |
| VM only (`0xAE000..0xBE000`) | 2682 ms |
| everything above `0xA3000` | 149 s |

so it is the **VM vendor-config area** the firmware cannot do without. Booting three times in a
row on the flash the previous boot left behind (`FM1_FLASH_IN` / `FM1_FLASH_OUT`) does not repair
it: boots 2 and 3 reboot at 284 ms again. Audio never starts in any of these runs.

## Full-duplex audio: modelled and verified (2026-12-14, third pass)

`fm1-soc` now models the second DMA channel the Black Box's audio driver uses:

| Register | Meaning | Model |
|---|---|---|
| `0x12E10` / `0x12E1C` | transmit buffer | `alnk_adr` (was `0x12E1C` only) |
| `0x12E14` | capture buffer | `alnk_rx`, new |
| `0x12E20` | words a half | `alnk_len` |
| `0x12E04` | `0xD5` = CH0 TX + CH1 RX, 24-bit right justified | `alnk_con1`, pends per channel |
| `0x12E00` bit 11 | start | arms both halves |

Each half raises the transmit pending as before and now also fills the capture half from the
pedal's input (`Periph::next_input`: a queued sample, a test tone, or silence), 24-bit
left-justified, **left channel only** as the pedal is wired.

`patches/blackbox_audio_test.rs` drives `Soc::advance` exactly as
`disposition-mvave-blackbox-pedal`'s `audio.h` programs the hardware, with the firmware's ISR
copying RX to TX:

```
$ cargo test --release -p fm1-soc --test blackbox_audio
test blackbox_full_duplex_audio ... ok
test result: ok. 1 passed
$ cargo test --release -p fm1-soc        # the rest of the crate
test result: ok. 168 passed; 0 failed
```

The probe reports the capture count too (`audio_captures=`), and `FM1_AUDIO_IN_TONE=<hz>` feeds
the capture channel with a guitar stand-in.

What this does **not** do: make UltraRig start its engine. It never writes `0x12E00`,
`0x12E10` or `0x12E14` at all, so `audio_halves=0` and `audio_captures=0` on the real image:

```
capture tone 440 Hz
time_ms=29025 ... resets=1 audio_halves=0 audio_captures=0 lcd_frames=62
```

## The VM path (2026-12-14)

The firmware only *reads* the VM area; it never writes it. Booting on the flash the previous run
left behind, with the VM zeroed first, gives:

| Boot | Flash | First reboot |
|---|---|---|
| 1 | VM zeroed | 2682 ms |
| 2 | flash from boot 1 | 1032 ms |

A larger RAM does not help either. `FM1_RAM` above 1 MiB wedges the machine: `cpu0` spins in RAM
code at `0x01c00cde` and every `Machine::run` returns at once with a reset still pending
(`resets=0`, `cpu1=None`), so the 1 MiB map is the only one that reaches the UI. The firmware does
clear from `0x01F00000`, which is past a 1 MiB map — that is the SDRAM window its boot sector
configures (`ENABLE_SDRAM`, `SDRAM_SIZE` in the `isd_config` at flash `0x3992`), not more SRAM.

and the VM area is still untouched afterwards (0 bytes). So zeroing only shifts *when* the
firmware gives up; it is not the data the firmware is missing, and no boot repairs it.

## How the RAM DSP library gets there (2026-12-14, fourth pass)

Watching the fill directly does not work: the block runner writes RAM inline, so a bus-level
trace of `0x01C00000..0x01C10800` logs nothing (`FM1_RAMW_TRACE`). Fingerprinting instead:

| Test | Result |
|---|---|
| 16-byte chunks of the RAM library found verbatim in the app image | **0 of 32** |
| the same, after undoing the SFC keystream (a scrambled copy) | 0 matches |
| the same, against the raw flash with the app image overlaid | no match |
| the same, with the VM/BTIF/USR areas zeroed first | byte-identical library |

So it is neither a plain nor a scrambled copy of any flash window we hold, and it does not come
from the vendor config areas. It executes without a decode error for 179 s, so it is real code,
not garbage - it is materialised by the firmware itself.

`FM1_WATCH_PC` snapshots registers at a chosen pc. At the faulting `0x01C00E60`:

```
watch pc hit: r0..r4=0x00000000 0x01c13654 0x00000000 0x00000080 0x01c13644 sp=0x01c2e7d0
```

`r0` is the NULL being dereferenced, and it comes out of a global structure at `0x01C136xx`, next
to the firmware's own boot log string `flash_powerup_ok`:

```
0x01c13620 73616c66 6f705f68 75726577 6b6f5f70   flash_powerup_ok
0x01c13640 00000000 00000000 00000000 00000000   (the globals are all zero)
0x01c13650 00000000 00000000 00000001 00024fa4
```

## Blocked on

The firmware needs the factory contents of VM/BTIF/USR that only a real unit or M-VAVE's image
has. Everything else this pass ruled out:

| Hypothesis | Test | Result |
|---|---|---|
| Idle-loop skipping causes it | `FM1_SKIP_IDLE=0/1` | same crash |
| The JIT miscompiles | `FM1_JIT=0`, `FM1_NO_RAM_BLOCKS=1` | same crash |
| Needs more RAM | `FM1_RAM=2 MiB/4 MiB` | 2 MiB same, 4 MiB breaks the loader |
| A held footswitch | `FM1_ADC_CH9=0/1023` | no change |
| USB host missing | emulated controller plugged | no change |
| Low battery | `FM1_ADC_CH8=600` | no change |
| Clock lock bit | `FM1_CLK08=...` | 0x8/0xffffffff wedge the core-1 release |

