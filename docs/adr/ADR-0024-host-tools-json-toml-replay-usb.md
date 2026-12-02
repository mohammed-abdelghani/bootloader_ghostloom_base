# ADR-0024: أدوات المضيف — `gl.toml` parser حقيقي، `--json`، session replay، usb link

- **الحالة:** مقبول (بقرار المالك)
- **التاريخ:** 2026-12-02
- **المهمة/السؤال المرتبط:** بنود المرحلة 0/2 — gl.toml، --json، replay، usb

## السياق

`docs/11` §1 يصف `gl.toml` و`--json` و`session replay` و`usb:` link منذ
التصميم، لكن التنفيذ الحالي: `gltoml.rs` قارئ subset يدوي (لا يفسّر TOML
حقيقيًا)، `--json` غير موجود، `replay` يرفض صراحة، و`usb:` مرفوض في
`open_link`. كلها بنود مطلوبة الآن ضد أجهزة وهمية.

## القرار

1. **`gl.toml`**: crate `toml = "0.9.8"` (MIT/Apache، مثبت بدقة في
   Cargo.lock) في `gl-cli` و`xtask`. الدلالات تبقى كما في docs/11 §1:
   مفاتيح flat top-level نصّية فقط (`board`, `link`, `kernel`, `dtb`,
   `initrd`, `cmdline`, `exposure`, `timeout`)؛ sections تُتجاهل مع تحذير.
  _parser حقيقي يحل محل `gltoml.rs` اليدوي (يبقى كـ wrapper).
2. **`--json` schema** (docs/11 §1 مفعّلًا):
   - `gl session ls` → مصفوفة JSON من كائنات session-summary.
   - `gl session show` → كائن JSON كامل للـ manifest.
   - `gl run --json` → JSONL على **stderr**: أحداث
     `link_up`, `session_open`, `upload_begin`, `upload_chunk`,
     `upload_end`, `session_state`, `session_close`, `record`, `error` —
     كل سطر `{"event": "...", "ts_ms": N, "device": "...", ...}`؛
     stdout يبقى خامًا للكونسول (لا يتغير). `--record DIR` يكتب حزمة `.ghost`
     (`manifest.yaml` + `images/<name>`) بنفس تنسيق `examples/session-manifest.yaml`.
3. **`session replay DIR --link SPEC`**: يعيد handshake + `SESSION_OPEN`
   (من manifest) + رفع `images/*` بترتيبها + `SESSION_CLOSE` — نفس مسار
   `gl run` عبر `LinkClient`.
4. **`usb:` link**: `usb` أو `usb:/dev/ttyACM0` أو `usb:/dev/pts/N` —
   USB CDC-ACM يظهر كـ tty serial؛ يُنفَّذ كـ `UartLink` على المسار
   (stty raw + reader thread). `usb` المجرّد يبحث في `/dev/ttyACM*` ثم
   `/dev/pts/*` بالترتيب ويختار أول جهاز موجود. غياب الجهاز = خطأ واضح.
   المحاكاة/testing عبر `tcp:` الموجود (لا حاجة لـ mock منفصل — loopback
   مغطى في `link_client::tests`).

## البدائل

- parser TOML يدوي موسّع: مرفوض — TOML معقد (escapes/tables/inline)؛
  إعادة اختراعه خطأ مؤكد.
- JSON schema مختلف عن docs/11: مرفوض — docs/11 يحدد الشكل العام؛ الـ ADR
  يثبّت أسماء الأحداث والحقول.

## النتائج

**إيجابية:** أوامر المضيف مكتملة ضد الأجهزة الوهمية؛ `.ghost` قابل لإعادة
التشغيل. **سلبية:** اعتماد `toml` جديد (يُقيَّم: MIT/Apache، بالغ النضج،
spec-1.1.0)؛ `usb:` علىcdc-serial فقط — gadget حقيقي يبقى مرحلة 3 (O-16).
