# UltraRig Black Box emulator probe

This is a native test of the real alpha 14.1 firmware, not a browser demo.
It uses [fm1-emu](https://github.com/joakimeriksson/fm1-emu) for the JieLi
AC791N CPU and peripherals. No firmware is included and nothing is written to
a physical pedal. The probe overlays the unmodified UltraRig app on stock
V17 flash in memory and uses the emulator's normal flash and boot paths.

Provide your own stock `BlackBox_017` `.fwsc` and the `a141pub_bb_app.bin`
from the [official UltraRig Linux archive](https://github.com/manuaguirre9/ultrarig/releases/tag/alpha14.1-blackbox).
The 022/023 app is not supported by this probe.

From the root of this fork:

```sh
git clone https://github.com/joakimeriksson/fm1-emu.git
git -C fm1-emu checkout --detach 59842cab93571ad73a763165e5e730c0c946f928
ln -s "$PWD/blackbox-probe/probe.rs" fm1-emu/crates/fm1-soc/examples/blackbox_probe.rs
FM1_RESET_TRACE=1 FM1_AUDIO_TRACE=1 cargo run \
    --manifest-path fm1-emu/Cargo.toml --release --locked -p fm1-soc \
    --example blackbox_probe -- /path/to/BlackBox_017.fwsc /path/to/a141pub_bb_app.bin
```

Reference SHA-256 values:

| Input | SHA-256 |
|---|---|
| Stock V17 `.fwsc` | `fa8e38dadf871c162e51b89d89a36d0117d93adca413a86516ad3f4dbaba9382` |
| UltraRig app | `952706b2efbd10438bb45f3e5e1a3264fef2c031c29465ddcd015da86daf4684` |

The firmware executes on both cores, registers its `usr_app_task`, and starts
triggering audio DMA, but it repeatedly requests a software reset. Stock V17
resets the same way after ~149 ms, so this is an emulator gap rather than an
UltraRig defect. The requesting path is the fault dispatcher at `0x020004c0`,
which falls through to the power-reset sequence at `0x02000572` when it cannot
classify the cause. No LCD frame is ever produced, so the chain never starts.

Speed is the second open question. This workload ran at 47 M instructions/s
interpreted and 63 M/s with the JIT enabled, while the pedal needs two cores at
396 MHz, i.e. about 792 M instructions/s. The published FM-1 figures for the
wasm build are 0.53–1.62x real time at 240 MHz, which leaves the browser build
several times short of what a live pedal would need. Both the boot fix and a
large performance win have to land before a browser demo is realistic.
