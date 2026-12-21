[English](#en) | [العربية](#ar)

<a id="en"></a>

# 03 — Building and running

## Requirements

- Rust, pinned by `rust-toolchain.toml`. The toolchain file selects the
  host toolchain and adds the firmware targets
  `aarch64-unknown-none-softfloat` and `riscv64gc-unknown-none-elf`.
- `qemu-system-aarch64`, `qemu-system-riscv64` for the emulated boards.
- `python3` plus the pinned packages in `scripts/requirements-assets.txt`
  (`fonttools`, `uharfbuzz`, `freetype-py`) to build the UI font atlas.
  Without them `gl-ui` falls back to a debug 5x7 font — a visible failure,
  not a silent one.
- `stty` on Linux/macOS for `gl --link uart:` and `gl --link usb:`.
- No other external dependencies: everything is built from sources in
  the repository.

## Workspace build

```
cargo build --workspace
cargo test --workspace
```

Host crates (`gl-cli`, `gl-simdev`, `xtask`) build for the host target.
Firmware binaries are gated behind the `firmware` feature and board
features, so `cargo build --workspace` and `cargo test --workspace`
compile only host-safe targets; board payloads are built through
`cargo xtask`.

## Building a device payload

```
cargo xtask build --board qemu-virt-aarch64
```

This runs `gl profile-build` for the board's `profile.yaml`, compiles
the board package plus `gl-runtime`, and links the ELF payload with the
board's `linker.ld`. Output lands under `target/` for the board's
architecture.

```
cargo xtask build-stub --board qemu-virt-aarch64
```

Builds the position-independent `glb-stub.bin` (boot-key window +
transparent pass-through image) plus the PT-8 test guest and assembles
the combined image under `target/stub/`.

## One-command demo

```
make demo                 # or: cargo xtask demo
make demo-docker          # the same inside Docker (docker/demo.Dockerfile)
```

`xtask demo` builds the ghost-kernel guest, boots `qemu-virt-aarch64`
at EL2 with the Ghost Layer resident, uploads the guest over GL-Link,
and verifies the write -> checkpoint -> rollback -> restore cycle
(`GK.demo.*` markers). `--cast <file>` records the guest console as an
asciinema cast; `--link <port>` overrides the default GL-Link port
(4781). A recording of a real run lives at `docs/demo.cast`.

## Running on QEMU

```
cargo xtask qemu --board qemu-virt-aarch64
```

Builds the payload, stages the machine DTB, boots QEMU with the serial
link exposed, and watches the console. Success prints
`R0 banner observed - PASS`.

Additional suites on the same board:

```
cargo xtask qemu --board qemu-virt-aarch64 --stub       # pass-through + key-window suite
cargo xtask qemu --board qemu-virt-aarch64 --mmu-bench  # MMU measurement harness
cargo xtask qemu --board qemu-virt-aarch64 --el2        # GRM / stage-2 monitor suite
```

`--link <port>` and `--link-secs <n>` keep QEMU running with its serial
endpoint on `tcp:127.0.0.1:<port>` for `n` seconds so host tools can
attach:

```
cargo xtask qemu --board qemu-virt-aarch64 --link 4444 --link-secs 120 &
cargo run -p gl-cli --bin gl -- console --link tcp:127.0.0.1:4444
cargo run -p gl-cli --bin gl -- run qemu-virt-aarch64 \
    --kernel <Image> --dtb <dtb> --initrd <initrd> \
    --cmdline "console=ttyAMA0" --link tcp:127.0.0.1:4444
```

Other QEMU boards: `qemu-riscv64-virt`, `ghost-port-proof`,
`xlnx-versal-virt` — same commands, different `--board`.

## Software device model

Boards with `kind: software` in `sim-device.yaml` run on the host via
`gl-simdev` instead of QEMU:

```
cargo run -p gl-simdev -- --device sim-usb-cdc --listen 127.0.0.1:4748
cargo run -p gl-cli --bin gl -- run sim-usb-cdc \
    --kernel <Image> --dtb <dtb> --cmdline "console=ttyAMA0" \
    --link tcp:127.0.0.1:4748
```

`gl-simdev` executes the real device logic (`gl_link::device::
DeviceSession` + `gl_core`) on in-memory HAL services, so `gl run`,
`gl console`, and `gl session` work exactly as against hardware.

## Assets and UI simulator

```
cargo xtask assets     # rebuild msg-*.bin, ui-font.glf within budgets
cargo xtask ui-sim     # render the GLB UI to PNGs under target/ui-sim/
cargo xtask ui-sim --board ghost-port-proof   # per-board geometry from build.prop
```

`ui-sim` reads `boards/<name>/build.prop` for display geometry and
product identity; explicit `--width`/`--height` flags override the file.

## Conformance

```
cargo xtask conformance --device qemu-virt-aarch64
cargo xtask conformance                      # every device
```

Runs checks C-01 through C-11 against the device and prints
`PASS`/`FAIL`/`SKIP(reason)` per check. See
[docs/04-development.md](04-development.md) for the check list and
`scripts/accept.sh` for the full gate.

## Profile tooling

```
cargo run -p gl-cli --bin gl -- profile-lint boards/qemu-virt-aarch64/profile.yaml
cargo run -p gl-cli --bin gl -- profile-build boards/qemu-virt-aarch64/profile.yaml --out /tmp/profile.glp
cargo run -p gl-cli --bin gl -- image-info <boot.img> [--vendor-boot <vendor_boot.img>]
```

`profile-lint` must print zero errors before `profile-build` produces
`profile.glp` (boards ship a prebuilt `profile.glp`; regenerate it after
editing `profile.yaml`).

## Troubleshooting

| Symptom | Likely cause |
|---|---|
| No console output at all | Wrong console base/baud in `profile.yaml`, or the payload was not loaded at `entry.load_addr` |
| Kernel stops immediately with no log | `earlycon` missing from cmdline, or the DTB does not describe the UART |
| Kernel panic mounting root | initrd not declared in `/chosen`, or storage nodes disabled while root is not initramfs |
| DTB corruption | DTB over 2 MiB or crossing a 2 MiB boundary, or overlapping the kernel image |
| Session reports TAMPERED | The guest wrote to storage: check G1/G2 guards and the allowlist |
| Warm reset erases the Black Box | `dram_retention` is not true for this device; fix the profile |
| `ui-sim` shows a tiny debug font | Python asset dependencies missing; install `scripts/requirements-assets.txt` and rerun `cargo xtask assets` |
| `gl run` fails to connect | QEMU not started with `--link`, wrong port, or `gl-simdev` not listening on the expected address |

All board-specific console addresses and memory maps are listed per board
in `boards/<name>/profile.yaml` and `boards/<name>/HARDWARE.md`; values
not yet measured on real hardware are marked `UNVERIFIED` or `ASSUMED`
in the profile comments (see
[docs/08-hardware-bring-up.md](08-hardware-bring-up.md)).

---

<div dir="rtl" lang="ar">

<a id="ar"></a>

## العربية

### المتطلبات

- Rust‏ مثبَّت عبر `rust-toolchain.toml`. يحدد الملف سلسلة الأدوات
  المثبتة ويضيف المعماريتين `aarch64-unknown-none-softfloat` و
  `riscv64gc-unknown-none-elf`.
- `qemu-system-aarch64` و`qemu-system-riscv64` للألواح المحاكاة.
- `python3` مع الحزم المثبتة في `scripts/requirements-assets.txt`
  (`fonttools` و`uharfbuzz` و`freetype-py`) لبناء أطلس خط الواجهة. بدونها
  يسقط `gl-ui` إلى خط debug بحجم 5x5 — فشل مرئي لا صامت.
- `stty` على Linux/macOS لوسائط `gl --link uart:` و`gl --link usb:`.
- لا اعتماديات خارجية أخرى: كل شيء يُبنى من مصادر في المستودع.

### بناء الـ workspace

```
cargo build --workspace
cargo test --workspace
```

تُبنى crates المضيف (`gl-cli` و`gl-simdev` و`xtask`) للمعمارية المضيفة.
ملفات الـ firmware التنفيذية محمية بميزة `firmware` وميزات اللوحات، لذا
يبني `cargo build --workspace` و`cargo test --workspace` الأهداف الآمنة
على المضيف فقط؛ وتُبنى حمولات اللوحات عبر `cargo xtask`.

### بناء حمولة جهاز

```
cargo xtask build --board qemu-virt-aarch64
```

يشغّل هذا `gl profile-build` لـ `profile.yaml` الخاص باللوحة، ويترجم
حزمة اللوحة مع `gl-runtime`، ويربط حمولة ELF عبر `linker.ld` الخاص
باللوحة. تذهب المخرجات تحت `target/` لمعمارية اللوحة.

```
cargo xtask build-stub --board qemu-virt-aarch64
```

يبني `glb-stub.bin` مستقل الموضع (نافذة مفتاح الإقلاع + صورة التمرير
الشفاف) مع ضيف اختبار PT-8 ويجمّع الصورة المدمجة تحت `target/stub/`.

### العرض التجريبي بأمر واحد

```
make demo                 # أو: cargo xtask demo
make demo-docker          # نفسه داخل Docker (docker/demo.Dockerfile)
```

يبني `xtask demo` ضيف ghost-kernel، ويقلع `qemu-virt-aarch64` في EL2
مع طبقة Ghost المقيمة، ويرفع الضيف عبر GL-Link، ويتحقق من دورة
الكتابة -> نقطة الحفظ -> التراجع -> الاستعادة (علامات `GK.demo.*`).
يسجّل `--cast <file>` كونسول الضيف كملف asciinema؛ ويتجاوز `--link
<port>` المنفذ الافتراضي (4781). تسجيل تشغيلة حقيقية في `docs/demo.cast`.

### التشغيل على QEMU

```
cargo xtask qemu --board qemu-virt-aarch64
```

يبني الحمولة ويجهّز DTB الجهاز ويشغّل QEMU مع كشف الرابط التسلسلي
ويراقب الكونسول. يطبع النجاح `R0 banner observed - PASS`.

حزم إضافية على اللوحة نفسها:

```
cargo xtask qemu --board qemu-virt-aarch64 --stub       # حزمة التمرير + نافذة المفتاح
cargo xtask qemu --board qemu-virt-aarch64 --mmu-bench  # أداة قياس MMU
cargo xtask qemu --board qemu-virt-aarch64 --el2        # حزمة GRM / Stage-2
```

يحافظ `--link <port>` و`--link-secs <n>` على QEMU يعمل مع بقاء منفذ
التسلسل على `tcp:127.0.0.1:<port>` لمدة `n` ثانية لتتمكن أدوات المضيف
من الاتصال:

```
cargo xtask qemu --board qemu-virt-aarch64 --link 4444 --link-secs 120 &
cargo run -p gl-cli --bin gl -- console --link tcp:127.0.0.1:4444
cargo run -p gl-cli --bin gl -- run qemu-virt-aarch64 \
    --kernel <Image> --dtb <dtb> --initrd <initrd> \
    --cmdline "console=ttyAMA0" --link tcp:127.0.0.1:4444
```

أجهزة QEMU الأخرى: `qemu-riscv64-virt` و`ghost-port-proof` و
`xlnx-versal-virt` — نفس الأوامر مع `--board` مختلف.

### نموذج الجهاز البرمجي

الألواح ذات `kind: software` في `sim-device.yaml` تعمل على المضيف عبر
`gl-simdev` بدل QEMU:

```
cargo run -p gl-simdev -- --device sim-usb-cdc --listen 127.0.0.1:4748
cargo run -p gl-cli --bin gl -- run sim-usb-cdc \
    --kernel <Image> --dtb <dtb> --cmdline "console=ttyAMA0" \
    --link tcp:127.0.0.1:4748
```

ينفّذ `gl-simdev` منطق الجهاز الحقيقي (`gl_link::device::
DeviceSession` + `gl_core`) على خدمات HAL في الذاكرة، لذا تعمل `gl run`
و`gl console` و`gl session` تمامًا كما على العتاد.

### الأصول ومحاكي الواجهة

```
cargo xtask assets     # إعادة بناء msg-*.bin وui-font.glf ضمن الميزانيات
cargo xtask ui-sim     # عرض واجهة GLB إلى PNGs تحت target/ui-sim/
cargo xtask ui-sim --board ghost-port-proof   # هندسة كل لوحة من build.prop
```

يقرأ `ui-sim` ملف `boards/<name>/build.prop` لأبعاد العرض وهوية
المنتج؛ وتتفوق أعلام `--width`/`--height` الصريحة على الملف.

### المطابقة

```
cargo xtask conformance --device qemu-virt-aarch64
cargo xtask conformance                      # كل جهاز
```

يشغّل الفحوص C-01 إلى C-11 على الجهاز ويطبع `PASS`/`FAIL`/`SKIP(reason)`
لكل فحص. راجع [docs/04-development.md](04-development.md) لقائمة
الفحوص و`scripts/accept.sh` للبوابة الكاملة.

### أدوات الـ Profile

```
cargo run -p gl-cli --bin gl -- profile-lint boards/qemu-virt-aarch64/profile.yaml
cargo run -p gl-cli --bin gl -- profile-build boards/qemu-virt-aarch64/profile.yaml --out /tmp/profile.glp
cargo run -p gl-cli --bin gl -- image-info <boot.img> [--vendor-boot <vendor_boot.img>]
```

يجب أن يطبع `profile-lint` صفر أخطاء قبل أن ينتج `profile-build` ملف
`profile.glp` (تشحن الألواح `profile.glp` مبنيًا مسبقًا؛ أعد توليده بعد
تعديل `profile.yaml`).

### استكشاف الأخطاء

| العَرَض | السبب المحتمل |
|---|---|
| لا مخرجات كونسول إطلاقًا | عنوان/baud الكونسول خطأ في `profile.yaml`، أو الحمولة لم تُحمَّل عند `entry.load_addr` |
| الكيرنال يتوقف فورًا بلا لوج | `earlycon` غائب من cmdline، أو DTB لا يصف UART |
| Kernel panic عند تركيب root | initrd غير مُعلَن في `/chosen`، أو عقد التخزين معطّلة بينما root ليس initramfs |
| تلف DTB | DTB أكبر من 2 MiB أو يعبر حد 2 MiB، أو يتداخل مع صورة الكيرنال |
| الجلسة تبلغ TAMPERED | الضيف كتب على التخزين: افحص حراس G1/G2 والـ allowlist |
| إعادة الضبط الدافئة تمحو الصندوق الأسود | `dram_retention` ليست صحيحة لهذا الجهاز؛ صحّح الـ profile |
| `ui-sim` يعرض خط debug صغيرًا | اعتماديات أصول Python ناقصة؛ ثبّت `scripts/requirements-assets.txt` وأعد `cargo xtask assets` |
| `gl run` يفشل في الاتصال | QEMU لم يُشغَّل بـ `--link`، أو منفذ خاطئ، أو `gl-simdev` لا يستمع على العنوان المتوقع |

كل عناوين الكونسول وخرائط الذاكرة الخاصة بالأجهزة مسردة في
`boards/<name>/profile.yaml` و`boards/<name>/HARDWARE.md` لكل لوحة؛
القيم التي لم تُقس بعد على عتاد حقيقي موسومة `UNVERIFIED` أو `ASSUMED`
في تعليقات الـ profile (راجع
[docs/08-hardware-bring-up.md](08-hardware-bring-up.md)).

</div>
