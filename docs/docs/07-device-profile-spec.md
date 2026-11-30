# 07 — مواصفة Device Profile (v0.3)

الـ Profile هو الوسيلة الأساسية لتخصيص GhostLoom لجهاز: **ملف تصريحي** يصف العتاد والسياسات. الكود (Board Package) لما لا يمكن وصفه. القرار: ADR-0007.

## 1. خط المعالجة

```
boards/<name>/profile.yaml ──(gl profile-lint)──► تحقق (schema + قواعد مخاطر)
          │
          └──(gl profile-build)──► profile.glp  (صيغة ثنائية مضغوطة، بنسخة schema وchecksum)
                                      │
                    مضمّن في الصورة أو يُرسل عبر GL-Link عند الجلسة
```

الـ firmware **لا يحلل YAML** (لا `std`). يقرأ `.glp` فقط عبر `gl-profile`. المصدر الأساسي YAML ويُدقَّق بـ `schemas/profile.schema.json`.

## 2. الأقسام

| القسم | المحتوى | إلزامي |
|---|---|---|
| `profile_version` | رقم نسخة الـ schema (عدد صحيح) | نعم |
| `device` | اسم، شركة، SoC، معمارية، معرّف عتاد | نعم |
| `maturity` | experimental / tested / verified | نعم |
| `entry` | افتراضات الدخول: `load_addr`، `el`، `dtb_in_x0`، حالة MMU | نعم |
| `memory` | مناطق RAM، مناطق ممنوعة، عناوين تحميل الصور | نعم |
| `console` | الكونسول الأساسي والاحتياطي (نوع، عنوان، baud، من ورثه) | نعم |
| `storage` | الأجهزة والأقسام ودور كل قسم وحمايته | نعم |
| `ghost` | إعدادات Ghost Layer (`05` قسم 11) | نعم |
| `guard` | مستويات الحراسة المطلوبة وقواعد `dtb_rules` ومعلومات Write-Protect | نعم |
| `risk_map` | `forbidden` / `watch` / `safe` لمناطق MMIO والأقسام | نعم |
| `hw_touch_allowlist` | نطاقات T1/T2 المسموحة (طرفيات GhostLoom) | نعم |
| `handoff` | بروتوكول التسليم، `el_for_guest`، DT overlays | لا |
| `sensors` | حرارة/جهد قابلة للقراءة وحدودها (Hardware Guard) | لا |
| `link` | وسائل GL-Link المتاحة وأولويتها (uart، usb-cdc، net) | نعم |
| `capabilities` | `dram_retention`، `el2_available`، `wp_temporary`، `usb_gadget`، `iommu` | نعم |
| `quirks` | قائمة أعلام لحالات خاصة بالجهاز | لا |

## 3. تفاصيل الحقول الأساسية

**`entry`:** `load_addr` (عنوان تحميل الـ payload كما يجده الـ Previous Stage)، `el` (EL2 أو EL1 المتوقع)، `dtb_in_x0` (bool)، `mmu_on_entry` (unknown/enabled/disabled؛ تجنّب on/off العاريتين لأن YAML 1.1 يفسرهما كقيم منطقية).

**`console`:** `primary: {type: pl011|ns16550|..., base: 0x..., baud: N, inherited: true}`. `inherited: true` = الإعداد (ساعة/baud) ورثناه ولا نغيّره (T1 فقط للسجلات).

**`storage`:** قائمة أجهزة: `id`, `type` (mmc|sd|nvme|spi-nor|virtio), `base`, `partitions` (name, start/size أو GPT، `role`)، `internal: true/false`. الأدوار: `bootloader`, `boot`, `system`, `vendor`, `data`, `calibration`, `other`. كل قسم له `protected: true/false` (الافتراضي true للداخلي).

**`risk_map`:** `forbidden` يجب أن يحوي (أو يصرّح `none` بسبب): efuse، otp، rpmb، أقسام bootloader والمعايرة. `watch`: مناطق تُراقب فقط (PMIC، متحكم الساعات). `safe`: طرفيات آمنة (UART).

**`hw_touch_allowlist`:** نطاقات `{base, size, class: T1|T2, owner: <device>}`. لا T3 أبدًا.

**`guard`:** `levels: [G0, G1]`, `dtb_rules` (انظر `examples/dtb-rules.yaml`)، و`write_protect: {type: emmc-temporary|sd-lock|none}` إن G2، و`mmio_ranges` إن G3.

## 4. مثال كامل (مختصر؛ انظر `examples/` للأمثلة الكاملة)

```yaml
profile_version: 1
device: {name: example-board, vendor: acme, soc: xyz1000, arch: aarch64}
maturity: experimental
entry: {load_addr: 0x80000000, el: EL2, dtb_in_x0: true, mmu_on_entry: unknown}  # UNVERIFIED
memory:
  ram: [{base: 0x80000000, size: 2GiB}]
  image_addrs: {kernel: 0x80200000, dtb: 0x8f000000, initrd: 0x88000000}
console:
  primary: {type: pl011, base: 0x1c28000, baud: 115200, inherited: true}
storage:
  - id: emmc0
    type: mmc
    base: 0x1c0f000
    internal: true
    partitions:
      - {name: boot, role: boot, protected: true}
      - {name: system, role: system, protected: true}
      - {name: data, role: data, protected: true}
ghost: {exposure: M0, guard_levels: [G0, G1], ram_budget: 25%, on_full: snapshot-abort, verify_scope: [boot, system]}
guard:
  levels: [G0, G1]
  dtb_rules: {disable_nodes: ["/soc/mmc@1c0f000"]}
risk_map:
  forbidden: [efuse, otp, rpmb, bootloader, calibration]
  watch: [pmic, clock-ctrl]
  safe: [uart0]
hw_touch_allowlist:
  - {base: 0x1c28000, size: 0x400, class: T1, owner: uart0}
link: {order: [uart, usb-cdc]}
capabilities: {dram_retention: false, el2_available: true, wp_temporary: false, usb_gadget: false, iommu: false}
```

## 5. قواعد الفحص (`gl profile-lint`)

| القاعدة | الشرط |
|---|---|
| L-001 | الـ schema صالح و`profile_version` مدعوم |
| L-002 | `risk_map.forbidden` موجود وغير فارغ (أو `none` بسبب موثّق) |
| L-003 | لا نطاق T3 في `hw_touch_allowlist` |
| L-004 | كل قسم داخلي `protected: true` ما لم يُعلَّل خلاف ذلك |
| L-005 | `guard.levels` يتضمن G0 وG1 على الأقل لحالة tested أو أعلى |
| L-006 | `ghost.warm_reboot_survive` يتطلب `capabilities.dram_retention: true` |
| L-007 | `G2` يتطلب `capabilities.wp_temporary` ونوع حماية مؤقت فقط (لا permanent/power-on) |
| L-008 | `G3` يتطلب `el2_available` و`mmio_ranges` |
| L-009 | عناوين الصور داخل RAM ولا تتداخل مع بعضها أو مع الـ payload أو منطقة Ghost |
| L-010 | `dtb_in_x0` مصرّح به |
| L-011 | `ram_budget` لا يتجاوز نسبة آمنة (تحذير فوق 50%) |
| L-012 | `console.primary` معرَّف، والعنوان ضمن allowlist |
| L-013 | أي قيمة موسومة UNVERIFIED تُحذَّر وتمنع الترقية إلى tested |

## 6. النضج (Maturity)

- **experimental:** يمر الـ lint ويقلع حتى الكونسول.
- **tested:** يجتاز مجموعة المطابقة على عتاد حقيقي عند صاحب الطلب، مع G1 على الأقل وقائمة مراجعة الأمان (`06` قسم 9).
- **verified:** يكرر مشرف مستقل الاختبارات على جهاز آخر من نفس الطراز.

## 7. الإصدارات

`profile_version` عدد صحيح يزيد عند أي تغيير غير متوافق في الـ schema. الـ firmware يرفض إصدارًا لا يعرفه. أدوات `gl profile-migrate` تحوّل الإصدارات القديمة. التغيير المتوافق (حقول اختيارية جديدة) لا يرفع الرقم لكنه يُوثَّق في سجل التغييرات.

## 8. توليد المسودة (`gl learn`)

يقرأ (T0 فقط) من النظام الأصلي أو DTB موجود: خريطة الذاكرة، الأجهزة، الأقسام، ويولّد `profile.yaml` مسودة مع وسم UNVERIFIED على كل ما استُنتج. المخصِّص يراجعها ويصنّف `risk_map`.

## 9. أقسام إضافية للهواتف (v0.4)

```yaml
display:                       # للهواتف
  framebuffer: {base: 0x0, width: 1080, height: 2400, stride: 4320, format: xrgb8888}   # UNVERIFIED
  flush: {type: none}          # none | register | hook  (register يتطلب allowlist T2)
input:
  keys:
    vol_up:   {type: gpio, base: 0x0, pin: 0, active_low: true}                          # UNVERIFIED
    vol_down: {type: gpio, base: 0x0, pin: 0, active_low: true}
    power:    {type: pmic-read, sid: 0, addr: 0x0}                                        # UNVERIFIED
boot_key:                      # نافذة المفتاح (يُثبَّت داخل الصورة وقت الحقن)
  key: vol_up
  timeout_ms: 2000
  detect_held: false
  show_message: true
  language: ar
install:
  modes: [T, I]                # الأنماط المدعومة لهذا الجهاز
  allowed_partitions: [boot]
  forbidden_partitions: [xbl, abl, aboot, lk, preloader, modem, persist, efs]
  known_stock_hashes: []       # اختياري
  max_extra_size: 8MiB
  min_battery_percent: 50
boot_image: {header_versions: [4], kernel_in: boot, dtb_in: vendor_boot, ramdisk_in: init_boot}   # UNVERIFIED
ui: {default_language: ar, rtl: true, theme: dark, accent: "#7C5CFF", reduced_motion: false}
```

**قواعد فحص إضافية:**

| القاعدة | الشرط |
|---|---|
| L-014 | ملف هاتف يصرّح `display` و`input.keys`، أو `headless: true` |
| L-015 | `display.flush` مصرّح؛ `register` يتطلب مدخل T2 في allowlist |
| L-016 | مدخلات `input.keys` للقراءة فقط (لا كتابة) |
| L-017 | `install.forbidden_partitions` غير فارغة وتتضمن القائمة الافتراضية |
| L-018 | `install.allowed_partitions` ⊆ {boot، init_boot، recovery} (و`vbmeta` أعلام فقط بتصريح) |
| L-019 | `boot_key.timeout_ms` بين 0 و10000، و`key` معرَّف في `input.keys` |
| L-020 | `ui.default_language` مدعومة، وعلم `rtl` متسق مع اللغة |

(ملاحظة: حقل `mmu_on_entry` وأمثال `on/off` تُكتب نصوصًا واضحة لتجنب تفسير YAML 1.1 لها كقيم منطقية.)
