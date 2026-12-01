# ADR-0021: ترميز حمولات GL-Link v1

- **الحالة:** مقترح (بطلب المالك لتثبيت الترميز البايتي قبل المصافحة)
- **التاريخ:** 2026-12-01
- **المهمة/السؤال المرتبط:** امتداد Phase 0 — GL-Link handshake/تفاوض

## السياق
`docs/10` §3 كان يصف **محتوى** رسائل التحكم (`HELLO`/`HELLO_ACK`/`LINK_PARAM`/`PING`/`ERROR`) ورسائل الجلسة/الملفات (`SESSION_*`/`FILE_*`/`LOG_EVENT`) دون تثبيت تخطيطها البايتي. بدون ذلك لا يمكن تنفيذ المصافحة/التفاوض دون اختراع حقول بروتوكول (INV-9)، وأي ترميز لاحق غير متوافق يحتاج ADR وترقيم إصدار (§7). الإطار نفسه (COBS + CRC32C) ثابت منذ P0-05؛ الناقص هو تخطيط الحمولات فقط.

## القرار
تثبيت تخطيط **little-endian** لحمولات رسائل التحكم على قناة `control`:

- `HELLO` = 21 بايت: `max_ver:u8 | caps:u32 | nonce[16]`.
- `HELLO_ACK` = 56 بايت: `ver:u8 | device_id[16] | profile_hash[32] | maturity:u8 | caps:u32 | mtu:u16`.
- `PING`/`PONG` = 4 بايت: `counter:u32`.
- `LINK_PARAM` = 8 بايت: `baud:u32 | mtu:u16 | window:u16`؛ `0` = أبقِ الحالي، `mtu`/`window` الفعّالان = الأصغر، `baud` يجب أن يتطابق إن اقترحه الطرفان.
- `ERROR` = `code:u8` + `text` UTF-8.

`device_id` = UUIDv4، `profile_hash` = SHA-256 لـ `profile.glp`، `maturity` = `0/1/2` بترتيب `gl_profile::Maturity`، و`caps` بتات `console/file/trace/debug/auth/session`. حمولات الجلسة/الملفات بنفس القواعد (LE + `str16`/`str8`): `SESSION_OPEN`(exposure/on_full/guard_levels/verify_scope/cmdline)، `SESSION_STATE`(state/stage/ts_ms/detail)، `SESSION_CLOSE`(reason/text)، `FILE_BEGIN/CHUNK/END/ACK/NAK`، `LOG_EVENT`(ts_us/stage/level/text)؛ `CONSOLE_DATA`/`TRACE_RECORD`/`DEBUG_PACKET` خام بلا تخطيط داخلي. التنفيذ في `gl-link::payload`؛ التوثيق في `docs/10` §3.1–3.2. **إصدار البروتوكول يبقى 1** — صيغة الإطار لم تتغير، وهذا يثبّت حمولات كانت غير محددة.

## البدائل
- ترك الحمولة غير canon وترك كل طرف يفسّرها: يمنع الاختبار الحتمي ويضاعف اختلاف المضيف/الجهاز.
- TLV/JSON داخل الحمولة: أثقل على `no_std` ويخالف نمط الإطار الثنائي ويحتاج محللًا جديدًا.
- رفع `PROTOCOL_VERSION` فورًا: غير لازم ما دامت صيغة الإطار ثابتة؛ يُرفع عند أول تغيير غير متوافق فعلي.

## النتائج
**إيجابية:** المصافحة/التفاوض/فتح الجلسة/نقل الملفات قابلة للتنفيذ والاختبار على المضيف، والتخطيط حتمي وموثق في `docs/10` §3.1–3.2 و`gl-link::payload`. **سلبية:** أي تغيير لاحق في هذه الحمولات = ADR + زيادة إصدار؛ `TRACE_RECORD`/`DEBUG_PACKET` تبقيان خامتين حتى تحديد محتواهما في مراحلهما.

## Revision (2026-12-02, protocol v2)

`SESSION_OPEN` اكتسب `session_id[16]` بعد `verify_count` مباشرة: معرّف الجلسة UUIDv4 الذي يولّده المضيف (docs/05 §4) ويردّده الجهاز في عقدة `ghostloom,session` عند التسليم. تغيير غير متوافق في التخطيط ⇒ `PROTOCOL_VERSION` يرفع إلى **2** (`HELLO` يتفاوض `max_ver` كالمعتاد). بقية الحمولات بلا تغيير.
