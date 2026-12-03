# 10 — بروتوكول GL-Link (مسودة v0.1)

بروتوكول بين المضيف والجهاز فوق أي وسيلة تدفق بايتات: UART، USB CDC-ACM، TCP. أي تغيير غير متوافق في صيغة الإطار أو الرسائل يتطلب ADR وزيادة رقم الإصدار.

## 1. التأطير (Framing)

كل إطار يُشفَّر بـ **COBS** وينتهي بالبايت `0x00` كفاصل، فيمكن استعادة التزامن بعد أي خطأ.

محتوى الإطار قبل التشفير:

| الحقل | الحجم (بايت) | الوصف |
|---|---|---|
| `ver` | 1 | إصدار البروتوكول |
| `type` | 1 | نوع الرسالة (انظر الجدول) |
| `chan` | 1 | القناة |
| `flags` | 1 | bit0: `ack_req`، bit1: `auth`، bit2: `compressed` |
| `seq` | 2 | رقم تسلسل لكل اتجاه |
| `len` | 2 | طول الحمولة |
| `payload` | len | الحمولة (MTU الافتراضي 1024، يُتفاوض) |
| `crc32c` | 4 | على الحقول السابقة كلها |

## 2. القنوات

| القناة | الرقم | الاستخدام |
|---|---|---|
| control | 0 | مصافحة، جلسة، حالة، أخطاء |
| console | 1 | بايتات الكونسول في الاتجاهين |
| log | 2 | أحداث سجل (`key=value`) |
| file | 3 | نقل الصور والـ Profile وحزم الجلسة |
| trace | 4 | سجلات I/O Trace |
| debug | 5 | نفق gdb-remote |

## 3. الرسائل

| النوع | القناة | الاتجاه | الحمولة |
|---|---|---|---|
| `HELLO` | 0 | م→ج | الإصدار الأقصى، قدرات المضيف، nonce |
| `HELLO_ACK` | 0 | ج→م | الإصدار المتفق عليه، معرّف الجهاز، hash الـ Profile، النضج، القدرات، MTU |
| `PING` / `PONG` | 0 | كلاهما | عدّاد |
| `LINK_PARAM` | 0 | كلاهما | تفاوض (baud، MTU، نافذة) |
| `SESSION_OPEN` | 0 | م→ج | الإعدادات: guard_levels، exposure، cmdline، verify_scope، on_full... |
| `SESSION_STATE` | 0 | ج→م | الحالة (INIT/ARMED/...) والمرحلة والزمن |
| `SESSION_CLOSE` | 0 | كلاهما | السبب |
| `ERROR` | 0 | كلاهما | كود + نص |
| `CONSOLE_DATA` | 1 | كلاهما | بايتات خام |
| `LOG_EVENT` | 2 | ج→م | زمن، مرحلة، مستوى، نص |
| `FILE_BEGIN` | 3 | م→ج | `id`, `role` (kernel/dtb/initrd/profile/overlay/bundle)، الحجم، sha256 |
| `FILE_CHUNK` | 3 | م→ج | `id`, `offset`, بيانات |
| `FILE_END` | 3 | م→ج | `id` |
| `FILE_ACK` / `FILE_NAK` | 3 | ج→م | `id`, الإزاحة التالية أو سبب الرفض |
| `FILE_CHUNK_Z` | 3 | م→ج | `id`, `offset`, `raw_len`, كتلة LZ4 (امتداد P3-14) |
| `FILE_SKIP` | 3 | ج→م | `id` — الملف مُرحَّل مسبقًا بنفس sha256 (امتداد P3-14) |
| `TRACE_RECORD` | 4 | ج→م | دفعة سجلات I/O |
| `DEBUG_PACKET` | 5 | كلاهما | حزمة gdb-remote |

**أرقام الأنواع على السلك (إضافة P0-05، INV-10):** المواصفة لم تثبّت أرقامًا؛ التنفيذ في `gl-link` يعتمد الجدول التالي كتعيين مبدئي — أي تغيير لاحق يتطلب ADR وترقيم إصدار (§7):
`HELLO=0x01, HELLO_ACK=0x02, PING=0x03, PONG=0x04, LINK_PARAM=0x05, SESSION_OPEN=0x10, SESSION_STATE=0x11, SESSION_CLOSE=0x12, ERROR=0x13, CONSOLE_DATA=0x20, LOG_EVENT=0x21, FILE_BEGIN=0x30, FILE_CHUNK=0x31, FILE_END=0x32, FILE_ACK=0x33, FILE_NAK=0x34, TRACE_RECORD=0x40, DEBUG_PACKET=0x50`.
**أكواد الأخطاء (§8) بترتيب الجدول:** `EPROTO=1 … ETIMEOUT=9`.

### 3.1 ترميز حمولات رسائل التحكم (مثبَّت — ADR-0021)

كل الحقول متعددة البايت **little-endian** (مثل ترويسة الإطار §1). الحمولات أدناه هي التخطيط الوحيد المعتمد على السلك؛ التنفيذ في `gl-link::payload`.

**`HELLO` (م→ج، 21 بايت):** `max_ver:u8 | caps:u32 | nonce[16]`.
**`HELLO_ACK` (ج→م، 56 بايت):** `ver:u8 | device_id[16] | profile_hash[32] | maturity:u8 | caps:u32 | mtu:u16`.
- `device_id` معرّف UUIDv4 للجهاز (نفس تنسيق SessionId)؛ `profile_hash` = SHA-256 لـ `profile.glp` النشط.
- `maturity`: `0=experimental, 1=tested, 2=verified` (نفس ترتيب `gl_profile::Maturity`).
- `caps` بتات: `bit0 console, bit1 file, bit2 trace, bit3 debug, bit4 auth, bit5 session`.

**`PING`/`PONG` (كلاهما، 4 بايت):** `counter:u32` — يُردّ بنفس القيمة.

**`LINK_PARAM` (كلاهما، 8 بايت):** `baud:u32 | mtu:u16 | window:u16`.
- القيمة `0` في أي حقل تعني «أبقِ الحالي». بعد تبادل الاتجاهين: `baud` يجب أن يتطابق إن اقترحه الطرفان، و`mtu`/`window` الفعّالان = الأصغر بين المقترحين (0 = بلا حد من ذلك الطرف).
- `mtu` هنا حد أقصى للحمولة قبل الضغط؛ `window` = عدد الإطارات غير المؤكدة في نقل الملفات (§4).

**`ERROR` (كلاهما، متغير):** `code:u8` (جدول §8) + `text` UTF-8 حتى نهاية الحمولة. كود غير معروف يُرفض محليًا ولا يُنشئ ردًا.

### 3.2 ترميز حمولات الجلسة والملفات (مثبَّت — ADR-0021)

السلاسل: `str16` = `len:u16` + bytes، `str8` = `len:u8` + bytes (الأقصر — لنطاقات `verify_scope`). التنفيذ في `gl-link::payload`.

**`SESSION_OPEN` (م→ج):** `exposure:u8 | on_full:u8 | reserved:u8 | guard_count:u8 | verify_count:u8 | session_id[16] | cmdline:str16 | guard_levels[u8]* | verify_scope:str8*`.
- `session_id`: معرّف الجلسة الذي يولّده المضيف (UUIDv4، docs/05 §4) — يردّده الجهاز في عقدة `ghostloom,session` بالـ DTB عند التسليم. أُضيف في **protocol v2** (ADR-0021 rev).
- `exposure`: `0=M0, 1=M1, 2=M2`؛ `on_full`: `0=snapshot-abort, 1=enospc, 2=compress, 3=spill-remote`؛ `guard_levels`: `0=G0 … 3=G3` (نفس ترتيب `gl_profile`).

**`SESSION_STATE` (ج→م):** `state:u8 | stage:u8 | ts_ms:u64 | detail:str16`.
- `state`: `0=INIT,1=ARMED,2=RUNNING,3=CRASHED,4=EXITED,5=FULL,6=VERIFY,7=CLEAN,8=TAMPERED,9=ABORT`؛ `stage`: `0=none, 1..7=S1..S7`.

**`SESSION_CLOSE` (كلاهما):** `reason:u8 | text:str16`؛ `reason`: `0=normal,1=abort,2=error,3=timeout`.
- على الجهاز (docs/04 §6): نهاية الجلسة بأي سبب — بما فيه سقوط الرابط — تؤدي إلى محاولة التسليم S8 **إذا** وُجدت صورة kernel مكتملة ومتحقق منها (sha256) في `image_addrs.kernel`؛ صورة جزئية أو غائبة ⇒ ركن آمن. المقاطع غير المكتملة تُمحى عند `FILE_BEGIN` فلا يمكن أن تبدو صالحة.
- **علامة التسليم `S8.handoff`:** قبل أي إخراج خام بعد الـ close، يبعث الجهاز `LOG_EVENT` بنص `S8.handoff` (stage=S8). بعدها يصبح السلك UART خامًا للضيف — لا GL-Link frames — فيتحوّل `gl run` إلى passthrough فوري. السبب مقاس: أي بايت خام بين إطارين يُغذّى لـ COBS decoder فيفسد المزامنة ويأكل الإطارات اللاحقة (بما فيها العلامة نفسها).

**`FILE_BEGIN` (م→ج):** `id:u32 | role:u8 | size:u64 | sha256[32]`؛ `role`: `0=kernel,1=dtb,2=initrd,3=profile,4=overlay,5=bundle`.
**`FILE_CHUNK` (م→ج):** `id:u32 | offset:u64 | data` (الباقي حتى نهاية الحمولة).
**`FILE_END` (م→ج):** `id:u32`.
**`FILE_ACK` (ج→م):** `id:u32 | next_offset:u64`.
**`FILE_NAK` (ج→م):** `id:u32 | reason:u8 | text:str16`.
**`FILE_CHUNK_Z` (م→ج، P3-14):** `id:u32 | offset:u64 | raw_len:u32 | lz4_block` — ضغط LZ4 **block** (وليس frame) يغطي `raw_len` بايت غير مضغوطة عند `offset`؛ يجوز مزجه مع `FILE_CHUNK` لكل مقطع على حدة.
**`FILE_SKIP` (ج→م، P3-14):** `id:u32` — الجهاز أنهى مسبقًا ملفًا بنفس `id`+`sha256` في الجلسة نفسها؛ على المضيف عدم إرسال مقاطع له والاعتبار بالمنجز.

**`LOG_EVENT` (ج→م):** `ts_us:u64 | stage:u8 | level:u8 | text:str16`؛ `level`: `0=trace,1=debug,2=info,3=warn,4=error`.

`CONSOLE_DATA`/`TRACE_RECORD`/`DEBUG_PACKET` حمولات خام تُمرَّر كما هي (console = بايتات، trace = دفعة سجلات I/O، debug = حزمة gdb-remote) — لا تخطيط داخلي في v1.

**`DEBUG_PACKET` opcodes (امتداد GhostLoom فوق "لا تخطيط داخلي"):** `payload[0]` يحدد العملية؛ الباقي حر. `opcode=1` = **panic injection** (conformance C-11): الجهاز يُشغّل مسار panic الحقيقي (Black Box + إيقاف آمن) — التنفيذ في `gl-link::payload::DEBUG_OP_PANIC` و`gl-runtime::link`.

## 4. الموثوقية

- `seq` لكل اتجاه؛ التكرارات تُهمل.
- إعادة إرسال عند غياب ACK خلال مهلة (200 ms افتراضيًا مع backoff).
- نافذة انزلاقية لنقل الملفات (4 قطع غير مؤكَّدة افتراضيًا) تُتفاوض.
- بعد فقد التزامن: تجاهل حتى `0x00` التالي.

## 5. الأداء والنقل

نقل صور كبيرة عبر UART بطيء: 20 MB عند 115200 baud ≈ 11.5 KB/s نظريًا (حوالي 29 دقيقة)، وعند 921600 baud ≈ 92 KB/s (حوالي 3.6 دقيقة). لذلك: (1) تفاوض السرعة (`LINK_PARAM`)، (2) ضغط على المضيف (`flags.compressed`، LZ4)، (3) **تخطي بالـ hash**: إن كانت الصورة موجودة في ذاكرة محتفظ بها يتخطى المضيف الإرسال، (4) نقل أسرع عبر USB/شبكة حيث تتوفر.

## 6. الأمان

- افتراض v1: اتصال محلي موثوق (وصول فيزيائي).
- على الشبكة: وضع `auth` اختياري بمفتاح مشترك (PSK) وHMAC مختصر في كل إطار بعد `HELLO`. لا تشفير في v1، ولا يُعرَّض على شبكات غير موثوقة.
- لا أوامر في GL-Link تتجاوز الحراس (لا «فعّل الكتابة»)؛ Promote له مسار تأكيد مستقل وفق `06` قسم 7.

## 7. الإصدارات والتوافق

يرسل المضيف `ver` الأقصى ويختار الجهاز الأدنى المشترك في `HELLO_ACK`. الرسائل المجهولة على القنوات غير الأساسية تُهمل؛ على control يُرد بـ `ERROR(ENOTSUP)`.

- **v1:** الحمولات كما في ADR-0021 الأولى.
- **v2:** `SESSION_OPEN` يحمل `session_id[16]` (ADR-0021 rev) — تغيير غير متوافق، version bump إلى 2.

## 8. أكواد الأخطاء المقترحة

`EPROTO` (إطار غير صالح)، `ECRC`، `ENOTSUP`، `EBUSY` (جلسة قائمة)، `ENOSPC` (لا مساحة للصورة)، `EPROFILE` (Profile مرفوض)، `EGUARD` (تعذّر تفعيل حارس)، `EVERIFY`، `ETIMEOUT`.

## 9. النقل على الهواتف (v0.4)

الوسيلة الأساسية USB (gadget) بمتحكم الهاتف (المرحلة 3). واجهتان محتملتان: CDC-ACM (تُرى كمنفذ تسلسلي، يناسب WebSerial) أو واجهة bulk خاصة بالمُصنِّف (vendor-specific، تناسب WebUSB). الاختيار قرار لاحق (يسجَّل في O-16 بعد التجربة). لا تعتمد GL-Link على بروتوكول fastboot.

**جانب المضيف (`gl --link usb[:path]`):** منفذ CDC-ACM يظهر على Linux كـ `/dev/ttyACM*` — `usb` يختار أول جهاز، و`usb:/dev/ttyACM0` يحدد جهازًا صراحة. المسار نفسه يقبل أي tty (مثل `/dev/pts/N`).

**محاكاة QEMU:** الجهاز كامل (الفيرموير + GL-Link + S8 handoff) يعمل على `xtask qemu --link pty` — السلك التسلسلي يُخرج على PTY ويُفتح من المضيف بـ `--link usb:/dev/pts/N`. الـ PTY مطابق كهربائيًا لكابل USB-serial، فيمرّ نفس الكود والمسار دون عتاد USB حقيقي. محاكي gadget/controller كامل بعتاد افتراضي ينتظر اختيار O-16 وجهاز بدعم USB device controller.
