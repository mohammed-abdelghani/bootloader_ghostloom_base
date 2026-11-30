# 21 — البناء وتخصيص المشروع للأجهزة

> دليل عملي للمطورين: كيف تبنى مخرجات GhostLoom، وكيف تخصصه لجهازك (Board Package + Device Profile + build.prop)، وقاعدة تسمية مستودع التخصيص. المراجع الحاكمة: `docs/13` (تخطيط المستودع)، `docs/08` (ترقيم اللوحة وسلم الإقلاع)، `docs/07` (الـ Profile)، `docs/18` (التثبيت والحقن)، ADR-0019/0020.

## 1. المتطلبات

- Rust مثبّت عبر `rust-toolchain.toml` (يُثبَّت الهدف `aarch64-unknown-none-softfloat` تلقائيًا للـ firmware).
- `python3` مع حزم `scripts/requirements-assets.txt` (`freetype` و`uharfbuzz`) لبناء أطلس الخط عند أول بناء لـ `gl-ui` (بدونها يسقط المحاكي لخط debug 5×7 — رؤية واضحة لا صمت).
- `qemu-system-aarch64` لاختبارات الإقلاع (`cargo xtask qemu`).
- لا اعتماديات خارجية أخرى: كل شيء vendored/مولَّد من مصدر المستودع (INV-8، ADR-0006).

## 2. أوامر البناء (xtask)

| الأمر | ما يفعله | المخرجات |
|---|---|---|
| `cargo xtask build --board <name>` | يبني جسم GLB الرئيسي (bin `payload` في `gl-runtime`) بـ linker script اللوحة وميزات `board-qemu,firmware` | `target/aarch64-unknown-none-softfloat/release/payload` (ELF aarch64 ثابت — يقلع في QEMU مباشرة عبر `-kernel`) |
| `cargo xtask build-stub --board <name>` | يبني الـ stub PIC + ضيف اختبار PT-8 ويجمعها مع الأصول | `target/stub/glb-stub.bin` (صورة الإقلاع القابلة للحقن لاحقًا في المراحل القادمة) و`target/stub/dump.bin` |
| `cargo xtask assets` | يرندر رسالة نافذة المفتاح (عربي/إنجليزي) وأطلس الخط | `target/assets/msg-<lang>.bin|.png` و`ui-font.glf` — بميزانية حجم تفشل عند التجاوز (docs/20 §4) |
| `cargo xtask ui-sim [--board <b>]` | يرندر واجهة GLB على المضيف — يقرأ `build.prop` اللوحة للأبعاد والهوية (F-090) | `target/ui-sim/home-<theme>-<lang>.png` |
| `cargo xtask qemu --board <name>` | إقلاع حي في QEMU مع مراقب كونسول ومهلة | `R0 banner observed — PASS` |
| `cargo xtask qemu --board <name> --stub` | حزمة التمرير الشفاف + فرع المفتاح | `ALL PASS` (PT-2/PT-5/PT-8) |

فحوص ما قبل الإعلان عن الإنجاز (docs/13 §9): `cargo fmt --check`، `cargo clippy --workspace --all-targets -- -D warnings`، `cargo test --workspace`، وسكربتات `scripts/check-{deps,write-paths,spec-refs,assets}.sh`.

## 3. ملف build.prop لكل جهاز (F-090، ADR-0020)

كل جهاز يحمل ملف `boards/<vendor>-<board>/build.prop` بصيغة Java-properties (`key=value`، تعليقات `#`) يقرؤه **أدوات المضيف والمحاكي فقط**:

| المفتاح | المعنى | المستهلك |
|---|---|---|
| `ro.product.manufacturer` | الشركة المصنعة (مثال: `samsung`) | هوية المحاكي + اقتراح اسم مستودع التخصيص (§4) |
| `ro.product.device` | الكود نيم الخاص بالجهاز/البورد (مثال: `a52`) | كما أعلاه |
| `ro.product.model` | اسم الطراز للعرض | بانر المحاكي |
| `ro.sf.lcd_density` | كثافة اللوحة | أدوات المضيف (حجم النص التقريبي) |
| `gl.display.width` / `gl.display.height` | **أبعاد الرسم** التي يستخدمها الرندرر/المحاكي | `cargo xtask ui-sim` |

قواعد:

- **build.prop ليس بديلًا عن الـ Profile:** الـ firmware يقرأ حقائق العرض من `profile.yaml` (`display.framebuffer` — docs/07 §9، INV-6). build.prop هو مصدر **host-side** للأدوات؛ حافظ على تطابق القيمتين. (ADR-0020).
- على عتاد حقيقي أبعاد العرض هي ما **ورثه** GhostLoom من المرحلة السابقة (INV-2: لا إعادة تهيئة للعرض) — كل قيمة عتاد غير مؤكدة تُعلَّم `UNVERIFIED` بتعليق حتى يؤكد مصدرًا موثقًا (INV-9). قيم لوحة QEMU اختيارات محاكاة وليست حقائق عتاد.
- القالب الجاهز: `docs/examples/build.prop.example`؛ `gl new-board` يولد ملفًا ابتدائيًا داخل اللوحة الجديدة.
- أبعاد صريحة (`--width/--height`) في `cargo xtask ui-sim` تتقدم على قيم الملف.

## 4. قاعدة تسمية مستودع التخصيص (F-091)

المطور الذي يخصص GhostLoom لجهاز معين (fork أو مستودع مشتق) يسمي مستودعه:

```
bootloader_ghostloom_<الشركة المصنعة>_<الكود نيم>
```

- حروف صغيرة kebab، الشرطة السفلية بين الأجزاء الثلاثة: `bootloader_ghostloom_samsung_a52`، `bootloader_ghostloom_xiaomi_spes`.
- «الكود نيم» هو اسم البورد/الجهاز المتعارف عليه في مجتمع المطورين (نفس قيمة `ro.product.device` في build.prop، ونفس `device.name` في profile.yaml بعد بادئة الشركة).
- `gl new-board <vendor>-<board>` يطبع الاسم المقترح تلقائيًا بعد التهيئة.
- المستودع الرئيسي (upstream) يظل موحدًا لكل الأجهزة — التسمية للمستودعات المشتقة فقط؛ مخرجات البناء تحتفظ بأسمائها التقنية في `target/`.

## 5. خطوات تخصيص جهاز جديد (ملخص docs/08 §5)

1. `gl new-board <vendor>-<board>` — هيكل اللوحة + profile.yaml أولي بكل شيء UNVERIFIED + build.prop ابتدائي.
2. صنّف `risk_map` و`hw_touch_allowlist` من مصادر موثقة (كل UNVERIFIED يحتاج مصدرًا — INV-9) واملأ `HARDWARE.md`.
3. عدّل `build.prop` (الأبعاد والهوية) وأبقِه متسقًا مع `display.framebuffer` في الـ Profile.
4. `gl profile-lint boards/<name>/profile.yaml` حتى يصفر بلا أخطاء (L-001…L-020 — docs/07).
5. اكتب Board Package (`Cargo.toml` + `src/lib.rs` في مجلد اللوحة) للـ drivers الناقصة — لا ثوابت لوحات في نوى المنطق (INV-6).
6. `cargo xtask build --board <name>` ثم `cargo xtask qemu --board <name>` واصعد سلم الإقلاع R0→R7 (docs/08 §6) مسجلًا النتائج في `tests/results/`.
7. استخدم `cargo xtask ui-sim --board <name>` لتطوير الواجهة بأبعاد جهازك الفعلية قبل أول إقلاع على العتاد.
8. حدّث `tests/conformance.yaml` بما يُتخطى ولماذا (docs/14 §4).
