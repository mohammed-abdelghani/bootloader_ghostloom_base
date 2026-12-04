[English](#en) | [العربية](#ar)

<a id="en"></a>

# 06 — Device profile reference

The device profile is the primary customization mechanism: a
**declarative file** describing the hardware and the policies. Code (the
board package) covers what cannot be described. The firmware never
parses YAML; it reads the compiled `.glp` binary through `gl-profile`.

## Processing pipeline

```
boards/<name>/profile.yaml --(gl profile-lint)--> validation (schema + risk rules)
        |
        +--(gl profile-build)--> profile.glp (binary, schema version + CRC32C)
                                      |
                    embedded in the image or sent over GL-Link at session time
```

`schemas/profile.schema.json` is the authoritative schema;
`gl profile-lint` enforces it plus the rules below. Boards ship a
prebuilt `profile.glp`; regenerate it after editing `profile.yaml`.

## Top-level fields

| Field | Required | Content |
|---|---|---|
| `profile_version` | yes | Schema version (integer, currently `1`) |
| `device` | yes | `name`, `vendor`, `soc`, `arch` (`aarch64`/`riscv64`/`arm32`), optional `hardware_id` |
| `maturity` | yes | `experimental` / `tested` / `verified` |
| `entry` | yes | Boot entry assumptions |
| `memory` | yes | RAM regions, forbidden ranges, image addresses |
| `console` | yes | Primary (and optional fallback) console |
| `storage` | yes | Storage devices and partitions |
| `ghost` | yes | Ghost Layer settings |
| `guard` | yes | Guard levels and rules |
| `risk_map` | yes | `forbidden` / `watch` / `safe` classification |
| `hw_touch_allowlist` | yes | Permitted T1/T2 register ranges |
| `handoff` | no | Guest EL, DT overlays, cmdline presets |
| `sensors` | no | Readable temperature/voltage sensors and limits |
| `link` | yes | Available GL-Link transports and their order |
| `capabilities` | yes | Device capability flags |
| `quirks` | no | Device-specific flag strings |
| `headless` | no | `true` for devices without display/input sections |
| `display` | no | Framebuffer geometry and flush mechanism |
| `input` | no | Physical keys (vol_up/vol_down/power) |
| `boot_key` | no | Boot-key window settings |
| `install` | no | Install modes and partition policy |
| `boot_image` | no | Expected Android boot image layout |
| `ui` | no | UI defaults (language, RTL, theme) |

Address fields accept integers; size fields accept integers or strings
like `512MiB`; percentages are strings like `"25%"`.

## Section details

### `entry`

| Field | Required | Meaning |
|---|---|---|
| `load_addr` | yes | Payload load address as the previous stage leaves it |
| `el` | yes | Expected exception level: `EL1` or `EL2` (verified against `CurrentEL`) |
| `dtb_in_x0` | yes | Whether `x0` carries a DTB pointer on entry |
| `mmu_on_entry` | no | `unknown` / `enabled` / `disabled` — write the word, never a YAML 1.1 boolean-looking `on`/`off` |

### `memory`

- `ram`: list of `{base, size}` usable RAM regions.
- `forbidden_ranges`: optional `{base, size, why}` regions the allocator
  must never touch (firmware areas, other cores' stacks).
- `image_addrs`: `{kernel, dtb, initrd}` guest image placement addresses.

### `console`

- `primary`: `{type, base, baud?, inherited?}` — `type` is a driver name
  (`pl011`, `ns16550`, ...); `inherited: true` means the configuration
  (clock/baud) was inherited from the previous stage and is not changed
  (read-only logging, T1 class).
- `fallback`: optional secondary console description.

### `storage`

A list of devices: `{id, type, base?, internal, partitions}`.
`type` is one of `mmc`, `sd`, `nvme`, `spi-nor`, `virtio`. Each
partition is `{name, role, protected}` with `role` in
`bootloader`/`boot`/`system`/`vendor`/`data`/`calibration`/`other`.
`internal: true` marks soldered/storage-internal devices; internal
partitions default to protected.

### `ghost`

| Field | Required | Default | Meaning |
|---|---|---|---|
| `exposure` | yes | — | `M0` hidden / `M1` materialized / `M2` ghost-blk |
| `guard_levels` | yes | — | Guard levels to arm (`G0`…`G3`) |
| `block_size` | no | 4 KiB | Shadow block size (power of two, 512 B–64 KiB) |
| `ram_budget` | yes | — | Share of RAM for the Ghost region (percent string) |
| `on_full` | yes | — | `snapshot-abort` / `enospc` / `compress` / `spill-remote` |
| `compress` | no | false | LZ4-compress shadow pages |
| `warm_reboot_survive` | no | false | Requires `capabilities.dram_retention: true` |
| `verify_scope` | no | boot+system | Partitions covered by pre/post verify |
| `export_snapshot` | no | usb | Allowed snapshot export destinations (`usb`, `network`, `serial`) |

### `guard`

- `levels`: guard levels to activate (cumulative).
- `dtb_rules`: `{disable_nodes, remove_aliases, add_reserved}` — the G1
  declarative rules applied to the guest DTB.
- `write_protect`: `{type}` — `emmc-temporary` / `sd-lock` / `none`
  (temporary only; permanent types do not exist).
- `mmio_ranges`: `{base, size, owner}` storage-controller MMIO windows
  protected by the G3 stage-2 monitor.

### `risk_map`

- `forbidden`: register/partition classes never touched (efuse, otp,
  rpmb, bootloader, calibration). May be empty only with a documented
  `forbidden_none_reason` (for example a pure QEMU virtual platform).
- `watch`: monitored-only ranges (PMIC, clock controller).
- `safe`: ranges owned by GhostLoom terminals (UART).

### `hw_touch_allowlist`

List of `{base, size, class, owner}` permitted hardware-touch ranges.
`class` is `T1` or `T2` only — the type system has no T3 variant.

### `handoff`

- `el_for_guest`: `EL1` or `EL2` target for the guest.
- `dt_overlays`: list of DT overlay names applied at S7.
- `cmdline_presets`: named cmdline strings for `gl run`/UI presets.

### `sensors`

List of `{id, kind, base?, min_milli?, max_milli?}` — `kind` is
`temperature` or `voltage`; values are thousandths of the unit. Used by
the Hardware Guard monitoring (read-only, T0).

### `link`

`order`: ordered list of `uart`, `usb-cdc`, `net` transports the device
offers; the core uses the first available.

### `capabilities`

| Flag | Required | Meaning |
|---|---|---|
| `dram_retention` | yes | DRAM survives warm reset (Black Box persistence) |
| `el2_available` | yes | EL2 usable by the payload (required for G3) |
| `wp_temporary` | yes | Temporary write-protect supported (required for G2) |
| `usb_gadget` | yes | USB device controller available |
| `iommu` | yes | IOMMU/SMMU present (extends G3 to DMA) |
| `watchdog` | no | Watchdog peripheral |
| `rng` | no | Hardware random source |
| `clock` | no | Clock control readable |
| `irq` | no | Interrupt controller manageable |

Declare only what is true; the core degrades gracefully on declared
gaps but a *required* protection capability that is missing aborts the
session rather than silently downgrading.

### `display`, `input`, `boot_key`, `install`, `boot_image`, `ui`, `headless`, `quirks`

Phone/UI-facing sections used by the GLB interface flow:

- `display`: `{framebuffer: {base, width, height, stride, format},
  flush: {type, base?, size?}}` — `format` in `xrgb8888`/`argb8888`/
  `bgrx8888`/`rgb565`; `flush.type` is `none`/`register`/`hook`
  (`register` needs a T2 allowlist entry).
- `input.keys`: `vol_up`/`vol_down`/`power`, each `{type: gpio|pmic-read,
  base?, pin?, active_low?, sid?, addr?}` — read-only inputs.
- `boot_key`: `{key, timeout_ms}` required; `key` is `vol_up`,
  `vol_down`, `power`, or a `+` combination; `timeout_ms` 0–10000;
  optional `detect_held`, `show_message`, `language`.
- `install`: `{modes, allowed_partitions, forbidden_partitions}`
  required; `modes` in `T`/`I`/`S`/`R`; `allowed_partitions` subset of
  `boot`/`init_boot`/`recovery`; optional `known_stock_hashes`,
  `max_extra_size`, `min_battery_percent`.
- `boot_image`: `{header_versions, kernel_in, dtb_in, ramdisk_in}` —
  expected Android boot image layout.
- `ui`: `{default_language, rtl, theme, accent, reduced_motion}`.
- `headless`: `true` declares a device with no display/input sections.
- `quirks`: free-form device quirk strings consumed by tools.

## Lint rules (`gl profile-lint`)

Findings with severity Error block `profile-build`; warnings are
reported only.

| Rule | Condition |
|---|---|
| L-001 | Schema valid and `profile_version` supported (enforced by the loader) |
| L-002 | `risk_map.forbidden` present and non-empty, or `forbidden_none_reason` documented |
| L-003 | No T3 range in `hw_touch_allowlist` (enforced by the type system — no T3 variant exists) |
| L-004 | Every internal partition is `protected: true` unless justified |
| L-005 | `guard.levels` includes at least G0 and G1 for `tested` maturity or higher |
| L-006 | `ghost.warm_reboot_survive` requires `capabilities.dram_retention: true` |
| L-007 | G2 requires `capabilities.wp_temporary` and a temporary-only protection type |
| L-008 | G3 requires `capabilities.el2_available` and `mmio_ranges` |
| L-009 | Image addresses inside RAM, non-overlapping with each other, the payload, or the Ghost region |
| L-010 | `dtb_in_x0` declared (enforced by the loader — required field) |
| L-011 | `ram_budget` does not exceed a safe share (warning above 50%) |
| L-012 | `console.primary` identified and its address inside the allowlist |
| L-013 | Any `UNVERIFIED`-tagged value warns and blocks promotion to `tested` |
| L-014 | A phone profile declares `display` and `input.keys`, or `headless: true` |
| L-015 | `display.flush` declared; `register` type requires a T2 allowlist entry |
| L-016 | `input.keys` are read-only (enforced by the type system — no write fields exist) |
| L-017 | `install.forbidden_partitions` non-empty and includes the default deny list |
| L-018 | `install.allowed_partitions` is a subset of {boot, init_boot, recovery} (vbmeta flags only with explicit declaration) |
| L-019 | `boot_key.timeout_ms` between 0 and 10000, and `key` defined in `input.keys` |
| L-020 | `ui.default_language` supported and the `rtl` flag consistent with the language |

## Maturity

- `experimental`: passes lint and boots to the console.
- `tested`: passes the conformance suite on real hardware at the
  requester's site, with at least G1 and the security checklist in
  [docs/09-security-model.md](09-security-model.md).
- `verified`: an independent maintainer reproduces the tests on another
  unit of the same model.

## Versioning

`profile_version` is an integer incremented on any incompatible schema
change; the firmware rejects versions it does not understand. Adding
optional fields is a compatible change and does not bump the number but
is documented in the change log.

## Examples

Annotated examples live in `examples/`: `profile-template.yaml`,
`profile-qemu-virt-aarch64.yaml`, `profile-phone-template.yaml`,
`dtb-rules.yaml`, `build.prop.example`, `session-manifest.yaml`,
`chaos.yaml`, `failure-pattern.yaml`, `crash-card.txt`.

---

<div dir="rtl" lang="ar">

<a id="ar"></a>

## العربية

ملف تعريف الجهاز (Device Profile) هو آلية التخصيص الأساسية: **ملف
تصريحي** يصف العتاد والسياسات. الكود (حزمة اللوحة) يغطي ما لا يمكن
وصفه. الـ firmware لا يحلّل YAML أبدًا؛ يقرأ ملف `.glp` الثنائي عبر
`gl-profile`.

### خط المعالجة

```
boards/<name>/profile.yaml --(gl profile-lint)--> تحقق (schema + قواعد مخاطر)
        |
        +--(gl profile-build)--> profile.glp (ثنائي، إصدار schema + CRC32C)
                                      |
                    مضمّن في الصورة أو يُرسل عبر GL-Link عند الجلسة
```

`schemas/profile.schema.json` هو المخطط المعتمد؛ ويفرض `gl
profile-lint` مخططه إضافة إلى القواعد أدناه. تشحن الألواح `profile.glp`
مبنيًا مسبقًا؛ أعد توليده بعد تعديل `profile.yaml`.

### الحقول العليا

| الحقل | إلزامي | المحتوى |
|---|---|---|
| `profile_version` | نعم | إصدار المخطط (عدد صحيح، حاليًا `1`) |
| `device` | نعم | `name` و`vendor` و`soc` و`arch` (`aarch64`/`riscv64`/`arm32`) و`hardware_id` اختياري |
| `maturity` | نعم | `experimental` / `tested` / `verified` |
| `entry` | نعم | افتراضات دخول الإقلاع |
| `memory` | نعم | مناطق RAM والنطاقات الممنوعة وعناوين الصور |
| `console` | نعم | الكونسول الأساسي (واحتياطي اختياري) |
| `storage` | نعم | أجهزة التخزين وأقسامها |
| `ghost` | نعم | إعدادات طبقة Ghost |
| `guard` | نعم | مستويات الحراسة والقواعد |
| `risk_map` | نعم | تصنيف `forbidden` / `watch` / `safe` |
| `hw_touch_allowlist` | نعم | نطاقات T1/T2 المسموحة |
| `handoff` | لا | EL الضيف وDT overlays ومجموعات cmdline |
| `sensors` | لا | حساسات حرارة/جهد مقروءة وحدودها |
| `link` | نعم | وسائل GL-Link المتاحة وترتيبها |
| `capabilities` | نعم | أعلام قدرات الجهاز |
| `quirks` | لا | سلاسل أعلام خاصة بالجهاز |
| `headless` | لا | `true` للأجهزة بلا أقسام عرض/إدخال |
| `display` | لا | هندسة الـ framebuffer وآلية التحديث |
| `input` | لا | المفاتيح الفيزيائية (vol_up/vol_down/power) |
| `boot_key` | لا | إعدادات نافذة مفتاح الإقلاع |
| `install` | لا | أنماط التثبيت وسياسة الأقسام |
| `boot_image` | لا | تخطيط صورة إقلاع Android المتوقع |
| `ui` | لا | افتراضيات الواجهة (لغة، RTL، ثيم) |

تقبل حقول العناوين أعدادًا صحيحة؛ وتقبل حقول الأحجام أعدادًا صحيحة أو
سلاسل مثل `512MiB`؛ والنسب سلاسل مثل `"25%"`.

### تفاصيل الأقسام

#### `entry`

| الحقل | إلزامي | المعنى |
|---|---|---|
| `load_addr` | نعم | عنوان تحميل الحمولة كما تتركه المرحلة السابقة |
| `el` | نعم | مستوى الاستثناء المتوقع: `EL1` أو `EL2` (يُتحقق منه مقابل `CurrentEL`) |
| `dtb_in_x0` | نعم | هل يحمل `x0` مؤشر DTB عند الدخول |
| `mmu_on_entry` | لا | `unknown` / `enabled` / `disabled` — تُكتب الكلمة ولا تُكتب `on`/`off` المشبوهتين في YAML 1.1 |

#### `memory`

- `ram`: قائمة مناطق `{base, size}` من RAM القابلة للاستخدام.
- `forbidden_ranges`: نطاقات `{base, size, why}` اختيارية لا يجوز
  للمخصص لمسها أبدًا (مناطق firmware ومكدسات الأنوية الأخرى).
- `image_addrs`: مواضع صور الضيف `{kernel, dtb, initrd}`.

#### `console`

- `primary`: `{type, base, baud?, inherited?}` — `type` اسم driver
  (`pl011` و`ns16550` وغيرها)؛ و`inherited: true` يعني أن الإعداد
  (الساعة/baud) ورثناه ولا نغيّره (تسجيل للقراءة فقط، فئة T1).
- `fallback`: وصف كونسول ثانوي اختياري.

#### `storage`

قائمة أجهزة `{id, type, base?, internal, partitions}`. النوع `type` أحد
`mmc` و`sd` و`nvme` و`spi-nor` و`virtio`. كل قسم هو `{name, role,
protected}` والدور `role` أحد `bootloader`/`boot`/`system`/`vendor`/
`data`/`calibration`/`other`. تعلّم `internal: true` أجهزة التخزين
الداخلية الملحومة؛ وأقسام الداخلية محمية افتراضيًا.

#### `ghost`

| الحقل | إلزامي | الافتراضي | المعنى |
|---|---|---|---|
| `exposure` | نعم | — | `M0` مخفي / `M1` مُجسَّد / `M2` ghost-blk |
| `guard_levels` | نعم | — | مستويات الحراسة المُفعَّلة (`G0`…`G3`) |
| `block_size` | لا | 4 KiB | حجم كتلة الشادو (قوة 2 بين 512 B و64 KiB) |
| `ram_budget` | نعم | — | حصة RAM لمنطقة Ghost (سلسلة نسبة) |
| `on_full` | نعم | — | `snapshot-abort` / `enospc` / `compress` / `spill-remote` |
| `compress` | لا | false | ضغط صفحات الشادو بـ LZ4 |
| `warm_reboot_survive` | لا | false | يتطلب `capabilities.dram_retention: true` |
| `verify_scope` | لا | boot+system | الأقسام المشمولة بالتحقق القبلي واللاحق |
| `export_snapshot` | لا | usb | وجهات تصدير اللقطة المسموحة (`usb` و`network` و`serial`) |

#### `guard`

- `levels`: مستويات الحراسة المُفعَّلة (تراكمية).
- `dtb_rules`: `{disable_nodes, remove_aliases, add_reserved}` — قواعد
  G1 التصريحية المطبَّقة على DTB الضيف.
- `write_protect`: `{type}` — `emmc-temporary` / `sd-lock` / `none`
  (مؤقت فقط؛ الأنواع الدائمة غير موجودة).
- `mmio_ranges`: نوافذ `{base, size, owner}` لـ MMIO متحكم التخزين
  المحمية بمراقب Stage-2‏ (G3).

#### `risk_map`

- `forbidden`: أصناف السجلات/الأقسام التي لا تُلمس أبدًا (efuse وotp
  وrpmb وbootloader ومعايرة). يجوز أن تكون فارغة فقط مع
  `forbidden_none_reason` موثّق (مثل منصة QEMU افتراضية محضة).
- `watch`: نطاقات مراقَبة فقط (PMIC ومتحكم الساعات).
- `safe`: نطاقات طرفيات يملكها GhostLoom‏ (UART).

#### `hw_touch_allowlist`

قائمة نطاقات `{base, size, class, owner}` المسموح لمسها. الصنف `class`
هو `T1` أو `T2` فقط — لا يوجد variant لـ T3 في نظام الأنواع.

#### `handoff`

- `el_for_guest`: الهدف `EL1` أو `EL2` للضيف.
- `dt_overlays`: قائمة أسماء DT overlays المطبَّقة في S7.
- `cmdline_presets`: سلاسل cmdline مسماة لمجموعات `gl run`/الواجهة.

#### `sensors`

قائمة `{id, kind, base?, min_milli?, max_milli?}` — النوع `kind` هو
`temperature` أو `voltage`؛ القيم بألف المقياس. تستخدمها مراقبة Hardware
Guard (قراءة فقط، T0).

#### `link`

`order`: قائمة مرتبة من وسائل `uart` و`usb-cdc` و`net` التي يوفرها
الجهاز؛ يستخدم الـ core أول المتاح.

#### `capabilities`

| العلم | إلزامي | المعنى |
|---|---|---|
| `dram_retention` | نعم | DRAM ينجو من إعادة الضبط الدافئة (استمرارية الصندوق الأسود) |
| `el2_available` | نعم | EL2 متاح للحمولة (مطلوب لـ G3) |
| `wp_temporary` | نعم | دعم الحماية المؤقتة للكتابة (مطلوب لـ G2) |
| `usb_gadget` | نعم | متحكم جهاز USB متاح |
| `iommu` | نعم | وجود IOMMU/SMMU (يوسّع G3 إلى DMA) |
| `watchdog` | لا | محيط مراقبة |
| `rng` | لا | مصدر عشوائية عتادي |
| `clock` | لا | تحكم الساعات قابل للقراءة |
| `irq` | لا | متحكم مقاطعات قابل للإدارة |

أعلِن فقط ما هو صحيح؛ يتدهور الـ core برشاقة مع النواقص المُعلنة لكن
قدرة حماية *مطلوبة* غائبة تُجهض الجلسة بدل التخفيض الصامت.

#### `display` و`input` و`boot_key` و`install` و`boot_image` و`ui` و`headless` و`quirks`

أقسام موجهة للهواتف/الواجهة يستخدمها تدفق واجهة GLB:

- `display`: `{framebuffer: {base, width, height, stride, format},
  flush: {type, base?, size?}}` — الصيغة `format` أحد `xrgb8888`/
  `argb8888`/`bgrx8888`/`rgb565`؛ ونوع `flush.type` هو `none`/`register`/
  `hook` (‏`register` يحتاج مدخل T2 في الـ allowlist).
- `input.keys`: `vol_up`/`vol_down`/`power`، كل منها `{type: gpio|
  pmic-read, base?, pin?, active_low?, sid?, addr?}` — مدخلات للقراءة
  فقط.
- `boot_key`: `{key, timeout_ms}` إلزاميان؛ المفتاح `key` هو `vol_up`
  أو `vol_down` أو `power` أو تركيبة بـ `+`؛ ‏`timeout_ms` بين 0 و10000؛
  واختياريًا `detect_held` و`show_message` و`language`.
- `install`: `{modes, allowed_partitions, forbidden_partitions}`
  إلزامية؛ الأنماط `modes` هي `T`/`I`/`S`/`R`؛ و`allowed_partitions`
  مجموعة جزئية من `boot`/`init_boot`/`recovery`؛ واختياريًا
  `known_stock_hashes` و`max_extra_size` و`min_battery_percent`.
- `boot_image`: `{header_versions, kernel_in, dtb_in, ramdisk_in}` —
  تخطيط صورة إقلاع Android المتوقع.
- `ui`: `{default_language, rtl, theme, accent, reduced_motion}`.
- `headless`: `true` يصرّح بجهاز بلا أقسام عرض/إدخال.
- `quirks`: سلاسل أعراف حرة تستهلكها الأدوات.

### قواعد lint‏ (`gl profile-lint`)

النتائج بخطورة Error تمنع `profile-build`؛ والتحذيرات تُبلَّغ فقط.

| القاعدة | الشرط |
|---|---|
| L-001 | المخطط صالح و`profile_version` مدعوم (يفرضه المحمّل) |
| L-002 | `risk_map.forbidden` موجود وغير فارغ، أو `forbidden_none_reason` موثّق |
| L-003 | لا نطاق T3 في `hw_touch_allowlist` (يفرضه نظام الأنواع — لا variant لـ T3) |
| L-004 | كل قسم داخلي `protected: true` ما لم يُعلَّل خلاف ذلك |
| L-005 | `guard.levels` يتضمن G0 وG1 على الأقل لنضج `tested` فأعلى |
| L-006 | `ghost.warm_reboot_survive` يتطلب `capabilities.dram_retention: true` |
| L-007 | G2 يتطلب `capabilities.wp_temporary` ونوع حماية مؤقت فقط |
| L-008 | G3 يتطلب `capabilities.el2_available` و`mmio_ranges` |
| L-009 | عناوين الصور داخل RAM ولا تتداخل مع بعضها أو مع الحمولة أو منطقة Ghost |
| L-010 | `dtb_in_x0` مصرّح به (يفرضه المحمّل — حقل إلزامي) |
| L-011 | `ram_budget` لا يتجاوز حصة آمنة (تحذير فوق 50%) |
| L-012 | `console.primary` معرَّف وعنوانه داخل الـ allowlist |
| L-013 | أي قيمة موسومة `UNVERIFIED` تحذّر وتمنع الترقية إلى `tested` |
| L-014 | ملف هاتف يصرّح `display` و`input.keys`، أو `headless: true` |
| L-015 | `display.flush` مصرّح؛ نوع `register` يتطلب مدخل T2 في الـ allowlist |
| L-016 | `input.keys` للقراءة فقط (يفرضه نظام الأنواع — لا حقول كتابة) |
| L-017 | `install.forbidden_partitions` غير فارغة وتتضمن قائمة المنع الافتراضية |
| L-018 | `install.allowed_partitions` مجموعة جزئية من {boot, init_boot, recovery} (أعلام vbmeta فقط بتصريح صريح) |
| L-019 | `boot_key.timeout_ms` بين 0 و10000، و`key` معرَّف في `input.keys` |
| L-020 | `ui.default_language` مدعومة وعلم `rtl` متسق مع اللغة |

### النضج

- `experimental`: يمر الـ lint ويقلع إلى الكونسول.
- `tested`: يجتاز مجموعة المطابقة على عتاد حقيقي عند صاحب الطلب، مع G1
  على الأقل وقائمة مراجعة الأمان في
  [docs/09-security-model.md](09-security-model.md).
- `verified`: يكرر مشرف مستقل الاختبارات على جهاز آخر من الطراز نفسه.

### الإصدارات

`profile_version` عدد صحيح يزيد عند أي تغيير غير متوافق في المخطط؛
يرفض الـ firmware الإصدارات التي لا يفهمها. إضافة حقول اختيارية تغيير
متوافق ولا ترفع الرقم لكنها تُوثَّق في سجل التغييرات.

### أمثلة

أمثلة مشروحة في `examples/`: `profile-template.yaml` و
`profile-qemu-virt-aarch64.yaml` و`profile-phone-template.yaml` و
`dtb-rules.yaml` و`build.prop.example` و`session-manifest.yaml` و
`chaos.yaml` و`failure-pattern.yaml` و`crash-card.txt`.

</div>
