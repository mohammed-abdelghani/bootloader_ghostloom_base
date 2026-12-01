# 11 — أدوات المضيف

أدوات المضيف مكتوبة بـ Rust (std) في `host/`، مستقلة عن الـ firmware وتشاركه `gl-link` و`gl-profile` فقط.

## 1. واجهة CLI (`gl`)

| الأمر | الوظيفة | المرحلة |
|---|---|---|
| `gl new-board <vendor>-<board>` | ينشئ هيكل جهاز من `_template` | 1 |
| `gl profile-lint <path>` | يتحقق من الـ Profile (L-001…) | 1 |
| `gl profile-build <path>` | يولّد `profile.glp` | 1 |
| `gl build <board>` | يبني صورة GhostLoom للجهاز | 1 |
| `gl run <board> --kernel K --dtb D --initrd R --cmdline "..."` | يبدأ جلسة ويقلع | 1 |
| `gl console` | كونسول وسجلات GL-Link | 1 |
| `gl dry-run` | يعرض ما سيُفعَّل بلا إقلاع | 2 |
| `gl learn --from <dtb\|dump>` | مسودة Profile (قراءة فقط) | 2 |
| `gl session ls\|show\|export\|replay` | إدارة الجلسات وحزم `.ghost` | 2 |
| `gl verify` | Pre/Post Verify للأقسام المحمية | 2 |
| `gl doctor` | يفحص الجهاز ويقترح قيم Profile ويعرض النضج | 3 |
| `gl duel A B` | مقارنة جلستين (Timeline وسجل) | 3 |
| `gl chaos --plan chaos.yaml` | يشغّل جلسة بحقن أعطال | 3 |
| `gl trace show\|replay` | I/O Trace | 3 |
| `gl ci` | وضع CI (قسم 3) | 3 |
| `gl bisect` | بحث آلي (قسم 4) | 4 |
| `gl promote` | ترقية مراقبة (المستوى 2) | 4 |

الأوامر تقبل `--board`, `--link tcp:host:port | uart:/dev/ttyX@baud | usb[:/dev/ttyACM0|/dev/pts/N]`, `--session-dir`, `--json`. ملف إعداد المشروع `gl.toml` (أو `--config PATH`) يحمل الافتراضات بصيغة `key = "value"` مسطّحة: `board`, `link`, `kernel`, `dtb`, `initrd`, `cmdline`, `exposure`, `timeout` —flags الصريحة تتقدم على الملف.

`--json`: `session ls` يطبع مصفوفة JSON، `session show` كائن JSON، و`run --json` يبث أحداث دورة الحياة (link_up/session_open/upload/session_close/record) كـ JSONL على stderr بينما يبقى stdout للكونسول الخام للضيف. `gl run --record DIR` يكتب حزمة جلسة قابلة لإعادة التشغيل (`manifest.yaml` + `images/<name>`)، و`gl session replay DIR --link SPEC` يعيد تشغيلها على الجهاز (handshake + SESSION_OPEN + رفع + close). سجل Black Box/Timeline على الجهاز ما زال Phase-2.

## 2. WebConsole

صفحة تعمل في متصفح مبني على Chromium عبر WebUSB وWebSerial (تعتمد على دعم المتصفح لهما، بلا تثبيت برامج). تعرض الكونسول، الـ Timeline، السجلات، حالة الجلسة، نتيجة Verify وCrash Card، وتتيح تنزيل حزمة الجلسة ورفع الصور. تستخدم نفس `gl-link` (مترجَمة إلى WASM).

## 3. وضع CI (`gl ci`)

للمختبرات وأنظمة مثل LAVA أو GitHub Actions:

| كود الخروج | المعنى |
|---|---|
| 0 | الجلسة نجحت (نمط النجاح ظهر) وVerify = CLEAN |
| 1 | فشل الـ Guest (نمط فشل أو انتهاء مهلة التشغيل) |
| 2 | TAMPERED |
| 3 | خطأ جهاز أو اتصال |
| 4 | خطأ Profile أو Pre-flight |
| 5 | مهلة كلية |

مدخلات: `--success-pattern "login:"`, `--fail-pattern "Kernel panic"`, `--timeout 300`, `--baseline timeline.json`. مخرجات: تقرير JUnit XML، حزمة جلسة `.ghost` كـ artifact، ملخص JSON.

## 4. البحث الآلي (`gl bisect`)

يتكامل مع `git bisect run`: لكل نسخة مرشحة يبني المستخدم الكيرنال (`--build "make -j"`)، ويرسله GhostLoom ويقلعه ويحكم بالنجاح/الفشل من الأنماط، ثم يعيد التشغيل. بما أن الجلسات لا تكتب على الفلاش، يمكن تكرارها عشرات المرات بلا بلى للتخزين.

## 5. حزمة الجلسة `.ghost`

أرشيف يحتوي: `manifest.yaml` (انظر `examples/session-manifest.yaml`)، الـ Profile، hashes الصور، سجل Black Box، Timeline، Crash Card، Pre/Post Verify، cmdline. تُستخدم للمشاركة وإعادة الإنتاج (`gl session replay`).

## 6. تجربة المطور

رسائل خطأ تذكر السبب والخطوة التالية. `--json` لكل أمر. أمر `gl explain <code>` لشرح أكواد الخطأ وقواعد الـ lint. إكمال تلقائي للصدفة.

العرض في الطرفية طبقة تنسيق منفصلة (`ui.rs` في `gl-cli`) بلا اعتماديات (ADR-0006): بانر ولوحات وأوسمة خطورة (`ERROR`/`WARN`/`OK`) وصفوف محاذاة، والحالة دائمًا رمز + كلمة وليس لونًا فقط (INV-14). تُفعَّل الألوان فقط عند طرفية تفاعلية، وتسقط تلقائيًا عند التمرير (`pipe`) أو CI أو عند ضبط `NO_COLOR` أو `TERM=dumb` — فتبقى المخرجات نصًا خالصًا قابلًا للتحليل. لا يغير هذا طبقة أكواد الخروج ولا معنى الرسائل.

## 7. أوامر التثبيت والواجهة (v0.4)

الأوامر `gl devices` و`gl image info` و`gl patch` و`gl boot-temp` و`gl install` و`gl backup` و`gl restore` و`gl uninstall` و`gl verify-install` موصوفة في `18` قسم 8. إضافات:

| الأمر | الوظيفة | المرحلة |
|---|---|---|
| `gl ui-sim` | يشغّل الواجهة على المضيف مع لوحة مفاتيح تحاكي الأزرار ولقطات PNG | 0 |
| `gl config push` | يدفع إعدادات الصورة (نافذة المفتاح، لغة، ثيم) بإعادة الحقن | 2 |
| `gl ui` | تحكم عن بُعد بالواجهة ونقل الشاشة | 4 |
