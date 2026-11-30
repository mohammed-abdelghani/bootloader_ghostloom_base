# 20 — لغات المشروع والأصول الثنائية

> القرار: ADR-0012. يوضح مزيج اللغات: **Rust + Assembly + أصول ثنائية (binary)**.

## 1. التقسيم

| الطبقة | اللغة | المسؤولية |
|---|---|---|
| المنطق | **Rust** (`no_std` + `alloc` بعد المخصص) | كل crates الـ firmware وأدوات المضيف |
| المستوى المنخفض | **Assembly** (AArch64 ثم RISC-V) | نقطة الدخول، متجهات الاستثناء، عمليات الـ cache/MMU/TLB، القفز إلى الكيرنال، trampoline للـ stub |
| الأصول والصور الجاهزة | **Binary artifacts** مُولَّدة من المصدر | stub، GLB main، خطوط، أيقونات، حزم نصوص، صور رسائل مرسومة، ملف `.glp`، وصفات الحقن |

«Binary» هنا تعني **أصولًا ومكوّنات ثنائية يبنيها المشروع بنفسه**، لا لغة برمجة. (إن كان المقصود شيئًا آخر فيُعدَّل هذا القسم.)

## 2. قواعد الـ Assembly

- مسموح فقط في: `arch/<arch>/` (الدخول، المتجهات، primitives الـ cache/MMU/TLB)، `gl-stub` (الـ trampoline)، `gl-grm` (مداخل EL2).
- يُكتب عبر `global_asm!`/`asm!` داخل Rust حيث أمكن، وبملفات `.S` قليلة صغيرة وموثّقة بالتعليقات.
- كل وحدة assembly لها اختبار (على QEMU) وتوثيق لما تفترضه من حالة السجلات.
- لا assembly لمنطق يمكن كتابته بـ Rust.

## 3. الأصول الثنائية

| الأصل | المصدر | يُبنى بـ | ملاحظات |
|---|---|---|---|
| `glb-stub.bin` | `gl-stub` | `xtask build-stub` | مستقل الموضع (PIC)، ترويسة Linux Image، صغير |
| `glb-main.bin` | `gl-runtime` وغيره | `xtask build` | يُفعَّل عند المفتاح |
| `ui-font.glf` | خط مرخّص (Noto Sans Arabic، OFL-1.1 — vendored في `assets/fonts/noto/`) | `xtask assets` + `scripts/build_font_atlas.py` | atlas مُشكَّل HarfBuzz وقت البناء (أشكال iso/init/med/fin لكل حرف + لاتيني/أرقام)، 8bpp alpha مع dx/dy/advance؛ **القياس: ~49 KiB، الميزانية: 256 KiB**؛ يُضمَّن عبر `gl-ui/build.rs` وinclude_bytes — RTL-ready |
| `*.gli` | أيقونات SVG/PNG | `xtask assets` | sprite sheets |
| `msg-<lang>.bin` (رسالة النافذة) | نص الرسالة + جدول `msg-glyphs.txt` من صنعنا | `xtask assets` / `assemble-stub` | صورة مرسومة 1bpp لكل لغة (عربي/إنجليزي) — ميزانية **2 KiB** لكل لغة؛ تخبز بعد الكيرنل في صورة الـ stub (docs/18 §2) |
| رسالة النافذة (`msg-<lang>.bin`) | نص الرسالة + خط | `xtask assets` | صورة مرسومة جاهزة لكل لغة |
| `profile.glp` | `profile.yaml` | `gl profile-build` | `07` |
| وصفة الحقن | `gl patch` | — | تسجل هاش الأصل وإصدار GLB والأحجام |

## 4. قواعد الأصول الثنائية

1. **كل أصل يُبنى من مصدر في المستودع** بأمر `xtask`؛ لا تُودَع ملفات ثنائية معتمة (opaque).
2. البناء **قابل للإعادة** (نفس الـ hash) وتُسجَّل الـ hashes في manifest الإصدار.
3. **لا blobs من المصنّعين**: لا يضمّن المشروع أو يوزّع ملفات OEM (INV-13). الصورة الأصلية يقدمها المستخدم ويعالجها محليًا.
4. الخطوط والأيقونات بترخيص حر موثّق، ويُسجَّل ترخيص كل أصل في `assets/LICENSES.md` (الخط الواجهي: OFL-1.1 — ADR-0018 مقبول).
5. حدود الحجم: كل أصل له ميزانية، ويفشل البناء إن تجاوزها — `ui-font.glf` ≤ **256 KiB**، `msg-<lang>.bin` ≤ **2 KiB**.
6. أدوات بناء الأصول: python مثبت الإصدارات (`scripts/requirements-assets.txt`: fonttools/uharfbuzz/freetype-py) لرندرة الخط؛ HarfBuzz وقت البناء فقط — الـ firmware يستلم composites جاهزة ولا يحمل محرك خطوط (ADR-0018 مقبول، O-18).

## 5. أمثلة على الحدود بين اللغات

```
[asm]  entry.S ──► [Rust] gl_main()  ──►  [Rust] أي منطق
[asm]  stub trampoline ◄── [Rust] gl-stub (قرارات: مفتاح؟ تمرير؟)
[asm]  jump_to_kernel(x0=dtb, ...) ◄── [Rust] gl-loader (تجهيز الصور)
```

## 6. التبعات

- التوثيق والاختبارات تغطي ثلاث لغات/أنواع: Rust (وحدة وproperty)، assembly (QEMU)، أصول (فحص ملفات: أبعاد، حجم، RTL، لقطات).
- المراجعة: تغييرات assembly والـ stub تحتاج مراجعين اثنين (`engineering-process`).
