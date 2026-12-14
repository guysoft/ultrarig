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

**Corrected (2026-12-14, fifth pass):** an earlier pass reported the RAM library was not a copy
anywhere in the app image. That was a byte-order mistake - `FM1_DUMP` prints numeric words, and
the library was compared with each word's bytes reversed. With memory order it is a verbatim
copy:

| Test | Result |
|---|---|
| 16-byte chunks of the RAM library found in the app image | **32 / 32** |
| where | `0x01C00000` = XIP `0x02090AA0`, contiguous |

So `RAM[x] = image[0x90AA0 + x]`: the firmware copies a block of its own code into RAM and runs
it there (as the stock firmware does with its DSP library).

Watching the fill at bus level logs nothing (`FM1_RAMW_TRACE`) because the block runner writes
RAM inline; the fingerprint above is what settles it.

`FM1_WATCH_PC` snapshots registers at a chosen pc. At the faulting `0x01C00E60`:

```
watch pc hit: r0..r4=0x00000000 0x01c13654 0x00000000 0x00000080 0x01c13644 sp=0x01c2e7d0
```

`r0` is the NULL being dereferenced. Running step-accurate (`FM1_NO_RAM_BLOCKS=1`) puts the
fault in flash code instead, one instruction before the event dispatch, so the NULL is not a
JIT artifact:

```
FM1_NO_RAM_BLOCKS=1 FM1_NULL_TRACE=1
null-page read at 0x0004 ... pc=0x02086f40
null-page read at 0x0000 ... pc=0x02086f40
time 1250 ms, 2672 interrupts, 0 audio halves
```

`0x02086f32..0x02086f3a` is `call 0x0206ccf8` in a loop (the task's receive), then
`0x02086f3e` takes the event word and `tbh`-dispatches it - the same shape as the stock V17
crash, and the NULL is inside that receive, i.e. the queue it works on is NULL.

The globals it reads sit next to the firmware's own boot log string `flash_powerup_ok`:

```
0x01c13620 73616c66 6f705f68 75726577 6b6f5f70   flash_powerup_ok
0x01c13640 00000000 00000000 00000000 00000000   (the globals are all zero)
0x01c13650 00000000 00000000 00000001 00024fa4
```

## SDRAM window (2026-12-14)

`0x01F00000` is already modelled: `SRAM2_BASE = 0x01f00000`, a 256 KB `Ram`. Widening it to the
whole 1 MiB up to the XIP base (`FM1_SRAM2_KB=1024`) changes nothing on the real image: the
reboot still lands at 292 ms with the identical fault and stack, and `audio_halves=0`:

```
== sram2 = 256KB    reset 1 at 292 ms ... audio_halves=0 audio_captures=0 lcd_frames=62
== sram2 = 1024KB   reset 1 at 292 ms ... audio_halves=0 audio_captures=0 lcd_frames=62
```

## The receive path, call by call (2026-12-14, sixth pass)

`--break-pc 0x0206be52` in the step-accurate front end logs every receive, with its arguments:

```
break c0 pc=0x0206be52 [448400]     rets=0x0206bf5c r0=0x01c3253c ...      (boot, both cores)
break c0 pc=0x0206be52 [439852802]  rets=0x0206ccfe r0=0x01c54764 r1=0x0000000c r2=0x000005d6
break c0 pc=0x0206be52 [439854660]  rets=0x0206ccfe r0=0x01c54764 r1=0x00000000 r2=0x02070342
break c0 pc=0x0206be52 [439922500]  rets=0x0206ccfe r0=0x01c57dfc r1=0x01c13654 r3=0x00000080
```

`r0` is a stack buffer each time - never NULL - and the last call (the one that ends in the
reboot) passes `r1 = 0x01C13654`, a global that reads **zero**. Tracing that call instruction by
instruction shows the chain ending in `0x01C00EDA` (= image `0x0209197A`) → `call 0x020918CE`,
which is `[0x01C13654 + cnum*4] += 1`: a per-core lock counter over that same zero global, and no
pointer dereference anywhere in the traced window.

Two conclusions from that:

1. the queue is not a NULL pointer - a *zero-initialised global* is what the receive works on;
2. the caller proceeds with whatever the receive leaves in the buffer instead of blocking, which is
   what a working RTOS message wait would do. The 0xFF event type the dispatcher rejects
   (`type - 0x4001 > 6`) is then uninitialised stack, not a posted message.

Disassembling the receive itself shows how it blocks - by polling, not by a scheduler sleep:

```
0206be68  call 0x0206ba80            ; take one message, 0 = none
0206be6e  if (r5 == 0) goto 0x0206be60
0206be60  r0 = 2
0206be62  call 0x0206bad0            ; sleep(2) and come back
```

So the loop *does* wait for a message. The fault is therefore the opposite of a missing block: the
take returns **success with a message whose type word the dispatcher rejects** (the `0xFF` on the
stack), and the queue it takes from is the zero-initialised global at `0x01C13654`. Next target:
why that take reports a message at all when the queue was never filled.

Also fixed while here: the debug pc/sp snapshots were shared between the two cores, so every
report mixed core 0 and core 1. `LAST_PC1`/`pc1=` now separate them (`pc0=0x02086f40
pc1=0x0200772a`).

## The queue itself (2026-12-14, seventh pass)

Instrumenting the take (`0x0206ba80`) shows the queue is a sentinel list whose head lives at
`[0x01C2BC64]`, and it works: `0x0206baa6` (the "got a message" exit) is reached with

```
break c0 pc=0x0206baa6 r0=0x01c326ac r1=0x01c13654 r2=0x1 r4=0x1c54880 ...
```

so messages are taken and handed to the caller. `0x01C13654` is not the queue - it is the
per-core lock counter the take increments (`[0x01C13654 + cnum*4] += 1`), and zero there is
correct.

It is also never written after boot. `FM1_RAMW_TRACE=0x01c13640:0x01c13680` (moved into the inline
store, which is the only path plain RAM stores take) shows exactly one writer, the BSS clear:

```
ramw 0x01c13640 <- 0x00000000 pc=0x020001ca
ramw 0x01c13644 <- 0x00000000 pc=0x020001ca
...
```

So that global is not the bug. What remains is the fault shape itself: two consecutive reads of
`0x0004` and then `0x0000`, which is what a routine does when it walks a struct through a NULL
pointer (`p->field`, then `p->field2`) - consistent with a task entry given a NULL argument
rather than with a corrupt queue.

## The safe-mode crash is the Bluetooth stack (2026-12-14, eighth pass)

Task-entry instrumentation settles it. The task that faults enters exactly once, with a NULL
argument:

```
--break-pc 0x2086ef8
break c0 pc=0x02086ef8 [439870206] sp=0x01c57e7c rets=0 r0-11=[0, a5a5a5a5, ...]
```

and its creation site names it:

```
02083e54  r0 = 0x02086EF8        ; task entry
02083e5a  r1 = 0x02065BCC        ; "btstack"
02083e60  call 0x02001034        ; task create
```

So the crashing task is **`btstack`**, started with a NULL context. The supervisor that starts it
parks afterwards (`r0 = 6000; sleep; goto`), and before starting it it waits on the baseband:

```
0208fd14  r2 = 0x0003101C          ; BBP port
0208fd1a  r3 = [r2+0]
0208fd1c  if ((r3 & 0x20000) != 0) goto 0x0208fd1a   ; wait while the RF die is busy
```

| RF-die reads | outcome |
|---|---|
| `0` (unmodelled default) | "not busy" at once: BT init runs against a dead radio, `btstack` gets a NULL context, NULL deref, reboot, safe mode |
| `0xFFFFFFFF` (`FM1_RF=ones`) | busy forever: **no reboot at all** (`resets=0`), boot parks on that poll |

That is why stock V17 and UltraRig both die the same way: both start the BT stack. Audio, the
preset/VM areas and the RAM library are not implicated.

Modelling the RF die is the remaining work, and `vibe/mvave/firmware/third_party/optimist_ble/hal/
fm1_ble_rf.h` documents the protocol locally: 0x14028 is `[22:20] busy, 0x10000 | address << 8 |
command`, and a BBP transaction on 0x3101C is `0x5B0000 | command << 8 | address`, with the LUT
values the stock firmware expects in `ble_rf_tables_v15.h`.

## RF-die / BBP model: the firmware boots (2026-12-14, ninth pass)

Modelled from the protocol documented in
`vibe/mvave/firmware/third_party/optimist_ble/hal/fm1_ble_rf.h`:

| Register | Model |
|---|---|
| `0x3101C` BBP port | command `0x80000 \| read << 16 \| reg << 8 \| data`; a write with bit 17 starts it and reads back clear, a read transaction leaves the register's byte in `[7:0]`; a 256-byte register file behind it |
| `0x14028` RF SPI CTL | stored, busy `[22:20]` always clear, `0x10000 \| addr << 8 \| cmd` accepted |
| `0x1402C` / `0x14030` / `0x14034` | data and wait registers stored |

Effect on the real image:

| | before | after |
|---|---|---|
| chip resets | 1 (safe mode) | **0** |
| NULL dereference | yes, twice | **none** |
| `lcd_frames` | 62 | **127** |
| screen | `SAFE MODE / Send a report from the app` | **the UltraRig splash** (`BLACKBOK…` + `ULTRARIG` logo) |
| `audio_halves` / `audio_captures` | 0 / 0 | 0 / 0 |

All 168 `fm1-soc` tests still pass.

So the safe-mode reboot is gone and the firmware runs its own boot. It then idles on the splash:
the step-accurate pc histogram puts almost all of the time in the calibrated delay loop at
`0x02090344..0x02090348` (`r0 = 4000000 / clk * -1000`, spun down) plus the P33 helper - i.e. the
Bluetooth supervisor's `sleep(6000)` cycle - and no ALNK register is written yet.

## The throughput ceiling (2026-12-14, tenth pass)

Raising the BT block's interrupts once after `rf_init` (`FM1_BLE_IRQ=2500`, IRQ 45 and 29 added to
the pending set) does not move the boot: the app stays on the splash with `lcd_frames=127` and no
ALNK write. Zero-filling the VM, the BTIF or everything above `0xA3000` does not help either (with
those fills the splash does not even draw).

The run also measures the ceiling that decides this project:

```
2500000000 steps -> time_ms=6433 emulated, wall=126.48 s      (5.1 % of real time, ~20x too slow)
```

The pedal's core is 396 MHz and executes roughly one instruction a cycle, so running it needs
~396 M instructions/s; this emulator does ~20 M/s on this workload (and was 47-63 M/s on the
earlier boot loops). The firmware cannot be run in real time - not in wasm, which is slower again -
and a non-real-time rendering would need about twenty minutes of compute per minute of audio.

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

