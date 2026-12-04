[English](#en) | [العربية](#ar)

<a id="en"></a>

# 08 — Hardware bring-up checklist

This document lists every assumption in the codebase and the profile that
is **not verified on real hardware**. Each entry gives the command to
verify it, the expected result, and what to update when it passes.

Current state: all validation so far ran on simulators (QEMU and the
`gl-simdev` software models). No physical device has been tested yet.
Values in `examples/` and board profiles that could not be verified are
tagged `UNVERIFIED`; rule L-013 blocks maturity `tested` while such a
tag remains.

Mark a checked item by removing the `UNVERIFIED` tag in
`boards/<board>/profile.yaml`, then rebuild `profile.glp` with
`gl profile-build` and re-run the conformance suite.

## 1. Entry assumptions (`entry`)

| Assumption | Where declared | How to verify | Expected result |
|---|---|---|---|
| Payload entry address `load_addr` | `entry.load_addr` | Boot the board from its previous stage and read the UART banner; the payload must reach S1 and print `S1.console` | Boot reaches S1 without an exception |
| Exception level `EL1`/`EL2` | `entry.el` | Boot; the device replies `HELLO_ACK` with caps and does not report `EGUARD`/`EPROTO` | `entry.el` matches `CurrentEL` at entry |
| `x0` carries a DTB pointer | `entry.dtb_in_x0` | Boot with the stock loader; a wrong value fails `gl-fdt` parse at S5 | DTB parsed; `gl boot-prep` output accepted |
| MMU state on entry | `entry.mmu_on_entry` | Set to `unknown` first, then observe `gl dry-run`/`doctor` output | `dry-run` prints the detected state |

## 2. Console (`console`)

| Assumption | How to verify | Expected result |
|---|---|---|
| `console.primary.base` UART MMIO address | `gl doctor <board> --link ...` then boot; console output must appear | Readable text on the serial terminal at the profile `baud` |
| `console.primary.baud` | Set the terminal to the profile baud before boot | No garbage; banner readable |
| `console.fallback` correctness | Disable primary in a test profile, boot | Output appears on the fallback device |

## 3. RAM (`memory`)

| Assumption | How to verify | Expected result |
|---|---|---|
| `memory.ram` regions cover real DRAM | Boot; Ghost region allocation prints region base/size | Region fully inside DRAM; no writes into forbidden areas |
| `memory.forbidden_ranges` | Fill RAM from the host with a pattern test, boot | No corruption of firmware-reserved ranges |
| `image_addrs` placement | Upload kernel/dtb/initrd, boot | Handoff to S8 produces a running guest kernel |

## 4. Capabilities (`capabilities`)

| Flag | How to verify | Expected result |
|---|---|---|
| `dram_retention` | Enable `ghost.warm_reboot_survive`, warm-reboot twice, `gl blackbox` the retained region | Black Box records survive the warm reset |
| `el2_available` | Set `guard.levels` to include `G3`, boot | G3 stage-2 monitor installed; TAMPERED on a forbidden MMIO write |
| `wp_temporary` | Enable `G2`, request write-protect, `gl install-plan --locked` | Temporary protect applied and released correctly |
| `usb_gadget` | Boot with a USB cable; enumerate `/dev/ttyACM*` | Device enumerates; `usb:` link works |
| `iommu` | Enable G3 DMA protection if implemented; issue DMA from guest | DMA to forbidden ranges blocked |
| `watchdog`, `rng`, `clock`, `irq` | Boot and observe `doctor` output | Capabilities detected or gracefully absent |

## 5. Storage (`storage`)

| Assumption | How to verify | Expected result |
|---|---|---|
| `storage[].base` and partition map | `gl session` + `gl install-plan --partition boot` | Correct partition selected; sizes match `lsblk`/vendor tool |
| `protected` flags | Attempt `gl install-plan` to a forbidden partition | Plan refused with `EGUARD`/`EPROFILE` |
| Write-protect type | `gl install-plan --locked`, verify on device | Temporary lock only; device boots stock after release |

## 6. Input and display (`input`, `display`, `boot_key`)

| Assumption | How to verify | Expected result |
|---|---|---|
| `input.keys` GPIO/PMIC readings | Press each key during the `boot_key` window | `gl doctor` reports the key; menu selects correctly |
| `display.framebuffer` geometry and format | Boot into GLB UI | Correct resolution, no tearing, colors match `format` |
| `display.flush` mechanism | Boot; observe screen updates | Framebuffer flushed per `flush.type` (`register` needs a T2 allowlist entry) |
| `boot_key.timeout_ms`/`key` | Hold the configured key at power-on | Boot menu appears; timeout respected |

## 7. Sensors (`sensors`)

| Assumption | How to verify | Expected result |
|---|---|---|
| `sensors[].base` and scaling | Boot; read via `gl doctor`/monitoring | Plausible milli-values; min/max bounds respected |

## 8. Transport (`link`)

| Assumption | How to verify | Expected result |
|---|---|---|
| `link.order` availability | Boot with only one transport connected | First available transport used; session opens |
| UART baud negotiation | Boot at non-default baud | `LINK_PARAM` negotiates; session stable |
| USB gadget path | Connect USB; `gl console --link usb` | `/dev/ttyACM*` enumerated; session opens |

## 9. Guards and risk map

| Assumption | How to verify | Expected result |
|---|---|---|
| `risk_map.forbidden` correctness | Attempt writes to each forbidden class | All refused; logged as TAMPERED attempts |
| `hw_touch_allowlist` ranges | Boot; check `doctor`/lint | Only listed ranges touched; T2 flush write works |
| `guard.dtb_rules` | Boot guest; inspect guest `/proc/device-tree` | Disabled nodes absent; aliases removed; reserved added |

## 10. Install flow (`install`, `boot_image`)

| Assumption | How to verify | Expected result |
|---|---|---|
| `install.modes` and partitions | `gl install-plan` dry-run on device | Plan matches policy; forbidden partitions refused |
| `boot_image.header_versions` | `gl image-info` on the stock image | Version recognized; patch produces bootable image |
| `known_stock_hashes` | `gl patch` on stock image | Original kernel preserved in payload |

## 11. Procedure per board

1. Create the board package (`gl new-board` / `gl device new`).
2. Fill `profile.yaml`; keep every unverifiable value `UNVERIFIED`.
3. `gl profile-lint`, then `gl profile-build`.
4. Run the conformance suite on a simulator first
   (`cargo xtask conformance` per [docs/04-development.md](04-development.md)).
5. Flash the payload on the real device using the vendor's method.
6. Work through this checklist top to bottom; record results.
7. When all `UNVERIFIED` tags are resolved, set `maturity: tested`
   (or `verified` after an independent reproduction).

## 12. Reporting results

When a check passes, remove the tag, rebuild, and note the device model,
board revision, and date in the board's `HARDWARE.md` (if present) or the
pull request description. When a check fails, keep the tag and describe
the observed behavior in the issue report.

---

<div dir="rtl" lang="ar">

<a id="ar"></a>

## العربية

تسرد هذه الوثيقة كل افتراض في الكود والـ profile **غير متحقق منه على
عتاد حقيقي**. كل بند يعطي الأمر للتحقق والنتيجة المتوقعة وما يُحدَّث
عند النجاح.

الحالة الحالية: كل التحقق حتى الآن جرى على المحاكيات (QEMU ونماذج
`gl-simdev` البرمجية). لم يُختبر أي جهاز فعلي بعد. القيم في `examples/`
وبروفايلات الألواح التي تعذر التحقق منها موسومة `UNVERIFIED`؛ وتمنع
القاعدة L-013 نضج `tested` ما دامت الوسوم قائمة.

يُعلَّم البند المُتحقَّق منه بإزالة وسم `UNVERIFIED` من
`boards/<board>/profile.yaml` ثم إعادة بناء `profile.glp` بـ
`gl profile-build` وإعادة تشغيل مجموعة المطابقة.

### 1. افتراضات الدخول (`entry`)

| الافتراض | أين يُصرَّح | كيف يُتحقق | النتيجة المتوقعة |
|---|---|---|---|
| عنوان دخول الحمولة `load_addr` | `entry.load_addr` | أقلع اللوحة من مرحلتها السابقة واقرأ لافتة UART؛ يجب أن تصل الحمولة إلى S1 وتطبع `S1.console` | الإقلاع يبلغ S1 بلا استثناء |
| مستوى الاستثناء `EL1`/`EL2` | `entry.el` | أقلع؛ يرد الجهاز `HELLO_ACK` بالقدرات ولا يبلّغ `EGUARD`/`EPROTO` | `entry.el` يطابق `CurrentEL` عند الدخول |
| `x0` يحمل مؤشر DTB | `entry.dtb_in_x0` | أقلع بالمحمّل الأصلي؛ قيمة خاطئة تفشل تحليل `gl-fdt` في S5 | DTB محلّل؛ ناتج `gl boot-prep` مقبول |
| حالة MMU عند الدخول | `entry.mmu_on_entry` | اضبط `unknown` أولًا ثم لاحظ ناتج `gl dry-run`/`doctor` | `dry-run` يطبع الحالة المكتشفة |

### 2. الكونسول (`console`)

| الافتراض | كيف يُتحقق | النتيجة المتوقعة |
|---|---|---|
| عنوان `console.primary.base` لبطاقة UART | `gl doctor <board> --link ...` ثم الإقلاع؛ يجب أن يظهر إخراج الكونسول | نص مقروء على الطرفية التسلسلية عند `baud` الـ profile |
| `console.primary.baud` | اضبط الطرفية على baud الـ profile قبل الإقلاع | لا رموز مشوّهة؛ اللافتة مقروءة |
| صحة `console.fallback` | عطّل الأساسي في profile تجريبي وأقلع | الإخراج يظهر على الجهاز الاحتياطي |

### 3. RAM‏ (`memory`)

| الافتراض | كيف يُتحقق | النتيجة المتوقعة |
|---|---|---|
| مناطق `memory.ram` تغطي DRAM الحقيقي | أقلع؛ طباعة تخصيص منطقة Ghost تعرض الأساس/الحجم | المنطقة داخل DRAM بالكامل؛ لا كتابات في مناطق ممنوعة |
| `memory.forbidden_ranges` | املأ RAM من المضيف باختبار نمط وأقلع | لا فساد لنطاقات firmware المحجوزة |
| مواضع `image_addrs` | ارفع kernel/dtb/initrd وأقلع | التسليم إلى S8 يشغّل كيرنال الضيف |

### 4. القدرات (`capabilities`)

| العلم | كيف يُتحقق | النتيجة المتوقعة |
|---|---|---|
| `dram_retention` | فعّل `ghost.warm_reboot_survive` وأعد الإقلاع الدافئ مرتين واستخدم `gl blackbox` على المنطقة المحتفظ بها | سجلات الصندوق الأسود تنجو من إعادة الضبط |
| `el2_available` | اجعل `guard.levels` تشمل `G3` وأقلع | مراقب Stage-2 لـ G3 مُثبَّت؛ TAMPERED عند كتابة MMIO ممنوعة |
| `wp_temporary` | فعّل `G2` واطلب حماية الكتابة و`gl install-plan --locked` | حماية مؤقتة مطبقة ومُحرَّرة صحيحًا |
| `usb_gadget` | أقلع بكابل USB؛ افحص `/dev/ttyACM*` | الجهاز يُسجَّل؛ رابط `usb:` يعمل |
| `iommu` | فعّل حماية DMA لـ G3 إن نُفِّذت؛ أصدر DMA من الضيف | DMA إلى نطاقات ممنوعة محظور |
| `watchdog` و`rng` و`clock` و`irq` | أقلع وراقب ناتج `doctor` | القدرات مكتشفة أو غائبة برشاقة |

### 5. التخزين (`storage`)

| الافتراض | كيف يُتحقق | النتيجة المتوقعة |
|---|---|---|
| `storage[].base` وخريطة الأقسام | جلسة `gl` + `gl install-plan --partition boot` | القسم الصحيح محدد؛ الأحجام تطابق أداة البائع |
| أعلام `protected` | حاول `gl install-plan` إلى قسم ممنوع | الخطة مرفوضة بـ `EGUARD`/`EPROFILE` |
| نوع حماية الكتابة | `gl install-plan --locked` وتحقق على الجهاز | قفل مؤقت فقط؛ الجهاز يقلع بالأصلي بعد التحرير |

### 6. الإدخال والعرض (`input` و`display` و`boot_key`)

| الافتراض | كيف يُتحقق | النتيجة المتوقعة |
|---|---|---|
| قراءات GPIO/PMIC لـ `input.keys` | اضغط كل مفتاح أثناء نافذة `boot_key` | `gl doctor` يبلّغ المفتاح؛ القائمة تختار صحيحًا |
| هندسة `display.framebuffer` والصيغة | أقلع إلى واجهة GLB | دقة صحيحة بلا تمزق؛ الألوان تطابق `format` |
| آلية `display.flush` | أقلع؛ راقب تحديثات الشاشة | تحديث الـ framebuffer وفق `flush.type` (`register` يحتاج مدخل T2) |
| `boot_key.timeout_ms`/`key` | اضغط المفتاح المضبوط عند التشغيل | قائمة الإقلاع تظهر؛ المهلة محترمة |

### 7. الحساسات (`sensors`)

| الافتراض | كيف يُتحقق | النتيجة المتوقعة |
|---|---|---|
| `sensors[].base` والمقياس | أقلع؛ اقرأ عبر `gl doctor`/المراقبة | قيم milli معقولة؛ حدود min/max محترمة |

### 8. النقل (`link`)

| الافتراض | كيف يُتحقق | النتيجة المتوقعة |
|---|---|---|
| توفر `link.order` | أقلع بوسيط نقل واحد فقط موصول | أول وسط متاح يُستخدم؛ الجلسة تُفتح |
| تفاوض baud على UART | أقلع عند baud غير افتراضي | `LINK_PARAM` يتفاوض؛ الجلسة مستقرة |
| مسار جهاز USB gadget | صِل USB؛ `gl console --link usb` | `/dev/ttyACM*` مسجّل؛ الجلسة تُفتح |

### 9. الحراس وخريطة المخاطر

| الافتراض | كيف يُتحقق | النتيجة المتوقعة |
|---|---|---|
| صحة `risk_map.forbidden` | حاول الكتابة في كل صنف ممنوع | كلها مرفوضة؛ تُسجَّل كمحاولات TAMPERED |
| نطاقات `hw_touch_allowlist` | أقلع؛ افحص `doctor`/lint | لا تُمس إلا النطاقات المدرجة؛ كتابة T2 تعمل |
| `guard.dtb_rules` | أقلع الضيف؛ افحص `/proc/device-tree` | العقد المعطّلة غائبة؛ الأسماء المستعارة محذوفة؛ المحجوز مضاف |

### 10. تدفق التثبيت (`install` و`boot_image`)

| الافتراض | كيف يُتحقق | النتيجة المتوقعة |
|---|---|---|
| `install.modes` والأقسام | `gl install-plan` تجريبي على الجهاز | الخطة تطابق السياسة؛ الأقسام الممنوعة مرفوضة |
| `boot_image.header_versions` | `gl image-info` على الصورة الأصلية | الإصدار معروف؛ patch ينتج صورة تقلع |
| `known_stock_hashes` | `gl patch` على الصورة الأصلية | الكيرنال الأصلي محفوظ في الحمولة |

### 11. إجراء لكل لوحة

1. أنشئ حزمة اللوحة (`gl new-board` / `gl device new`).
2. املأ `profile.yaml`؛ أبقِ كل قيمة غير قابلة للتحقق موسومة `UNVERIFIED`.
3. `gl profile-lint` ثم `gl profile-build`.
4. شغّل مجموعة المطابقة على محاكٍ أولًا
   (`cargo xtask conformance` وفق [docs/04-development.md](04-development.md)).
5. اكتب الحمولة على الجهاز الحقيقي بطريقة البائع.
6. اعمل على هذه القائمة من الأعلى للأسفل؛ سجّل النتائج.
7. عند حل كل وسوم `UNVERIFIED` اضبط `maturity: tested` (أو `verified`
   بعد إعادة إنتاج مستقلة).

### 12. الإبلاغ عن النتائج

عند نجاح فحص، أزل الوسم وأعد البناء وسجّل طراز الجهاز ومراجعة اللوحة
والتاريخ في `HARDWARE.md` الخاص باللوحة (إن وُجد) أو وصف طلب الدمج. عند
فشل فحص، أبقِ الوسم وصف السلوك المرصود في تقرير المشكلة.

</div>
