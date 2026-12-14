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

## What is needed to go further

1. A working black box for the emulator: I2S codec (PA4-PA7 clocks, DAT0 out, DAT1 in,
   amp on PA9), the ADC ladder on channel 9, the panel LEDs and the display controller's ID
   and init sequence. None of these are documented publicly; the closest written sources are
   `isod89/openpocket`'s handbook (board facts, "external ADC/DAC") and the GPL
   `guysoft/disposition-mvave-blackbox-pedal` firmware, which drives ALNK0 full duplex.
2. A reason the audio task stays blocked. Without the firmware's own diagnostics this is
   guesswork; the app prints nothing to UART, the debug box or RAM.
