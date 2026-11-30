# 08 — الـ HAL وحزمة اللوحة وسلم الإقلاع

## 1. الفلسفة

الـ core لا يعرف عتادًا. يتعامل مع **traits** في `gl-hal`. جهاز جديد = Profile + (غالبًا) استخدام drivers عامة جاهزة + Board Package صغير لما ينقص.

## 2. الـ traits الأساسية (`gl-hal`)

```rust
pub trait Console {
    fn write(&mut self, bytes: &[u8]);
    fn read(&mut self, buf: &mut [u8]) -> usize;   // غير حاجب، يعيد ما توفر
}
pub trait Timer {
    fn now_us(&self) -> u64;
    fn delay_us(&self, us: u32);
}
pub trait BlockRead { /* انظر 05 قسم 10 */ }
pub trait MemoryMap {
    fn regions(&self) -> &[MemRegion];
    fn reserve(&mut self, base: u64, size: u64, why: &'static str);
}
pub trait Sensor {
    fn read_milli(&mut self) -> Result<i32, SensorError>;  // °C×1000 أو mV
    fn kind(&self) -> SensorKind;
}
pub trait Reset { fn warm_reset(&self) -> !; fn halt(&self) -> !; }
pub trait ByteLink {                      // وسيلة نقل لـ GL-Link
    fn send(&mut self, bytes: &[u8]) -> Result<usize, LinkError>;
    fn recv(&mut self, buf: &mut [u8]) -> Result<usize, LinkError>;
    fn mtu(&self) -> usize;
}
// لاحقًا: UsbGadget، NetDevice
```

**قاعدة:** تغيير توقيع trait أساسي يتطلب ADR وزيادة إصدار الـ ABI.

## 3. مكتبة الـ drivers (`gl-drivers`)

| الـ driver | الاستخدام | المرحلة |
|---|---|---|
| `pl011` | كونسول (QEMU virt وكثير من اللوحات) | 0 |
| `ns16550` | كونسول شائع | 1 |
| `virtio-blk` (MMIO) | Backing وهمي في QEMU للاختبار | 0 |
| `sdhci` | قراءة SD/eMMC (قراءة فقط) | 1 |
| `dwc3` أو `dwc2` أو غيره | USB gadget (CDC-ACM أو bulk) | 3 (UNVERIFIED أي متحكم على كل هاتف) |
| `xhci-host`/net | شبكة/USB host | 3–4 |
| `gpio-keys` | قراءة مفاتيح الصوت (قراءة فقط) | 1 |
| `spmi-read` / `pmic-key` | قراءة حالة مفتاح الطاقة عبر PMIC (قراءة فقط، T0 مقيّدة) | 1–2 (UNVERIFIED لكل عائلة) |
| `fb-simple` | ميراث الـ framebuffer و`display.flush` حسب الجهاز | 1 |
| `ufs-hci` / `emmc` | قراءة تخزين الهواتف (قراءة فقط) | 3 |

كل driver: `unsafe` للـ MMIO فقط عبر طبقة سجلات (مثل مكتبات تعريف السجلات)، ويمر كل وصول بفحص الـ allowlist (`06` قسم 3).

## 4. حزمة اللوحة (Board Package)

```rust
pub trait Board {
    /// يبني الخدمات من الـ Profile. لا يغيّر أي عتاد من الفئة T3.
    fn init(profile: &Profile) -> Result<BoardServices, BoardError>;
}
pub struct BoardServices {
    pub console: Box<dyn Console>,
    pub timer: Box<dyn Timer>,
    pub backing: Vec<(StorageId, Box<dyn BlockRead>)>,
    pub links: Vec<Box<dyn ByteLink>>,
    pub sensors: Vec<Box<dyn Sensor>>,
    pub reset: Box<dyn Reset>,
}
```

يجب أن يعتمد الـ Board Package على `gl-hal` و`gl-drivers` فقط. إن كان الجهاز يستخدم عتادًا قياسيًا موجودًا فإن `board.rs` يقتصر على ربط الـ Profile بالـ drivers.

## 5. خطوات تخصيص جهاز جديد

1. `gl new-board <vendor>-<board>`: ينشئ الهيكل من `_template`.
2. `gl learn` (قراءة فقط) لتوليد مسودة الـ Profile، ثم مراجعتها يدويًا.
3. تصنيف `risk_map` و`hw_touch_allowlist` وتحديد الأقسام المحمية.
4. `gl profile-lint`، وإصلاح الأخطاء.
5. اختيار drivers العامة؛ كتابة `board.rs` لما ينقص.
6. `gl build` ثم `gl dry-run` لرؤية الحماية المفعّلة قبل أي إقلاع.
7. صعود سلم الإقلاع (قسم 6).
8. تشغيل مجموعة المطابقة وتحديث `tests/results/`.
9. فتح PR بحالة `experimental`.

**أول مرة** قد يلزم UART مؤقتًا لرؤية الدرجة R0–R2 قبل أن يعمل بديله (GL-Link عبر USB/شبكة).

## 6. سلم الإقلاع (Bring-up Ladder)

| الدرجة | الهدف | معيار النجاح |
|---|---|---|
| **R0** | الـ payload يعمل ويطبع | رسالة الإقلاع تظهر على الكونسول |
| **R1** | الكشف عن الذاكرة | خريطة الذاكرة من DTB تطابق الـ Profile |
| **R2** | الذاكرة قابلة للاستخدام | المخصص يعمل واختبار ذاكرة سريع ينجح في منطقة الـ heap |
| **R3** | قراءة التخزين | قراءة جدول الأقسام وحساب checksum لقسم، دون أي كتابة |
| **R4** | GL-Link | اتصال المضيف واستلام ملف وفحص سلامته |
| **R5** | إقلاع كيرنال في الذاكرة (M0) | يصل الكيرنال لأول لوج (earlycon) ثم initramfs shell |
| **R6** | Guard وVerify | G1 يعطّل عقد التخزين (تظهر معطّلة في الـ Guest) وPost Verify = CLEAN |
| **R7** | نضج tested | مجموعة المطابقة تنجح على العتاد، وقائمة مراجعة الأمان مكتملة |

كل درجة لها اختبار آلي أو يدوي موثّق، ونجاحها يسجَّل ويرفع `maturity` تلقائيًا في `gl doctor`.

## 7. أخطاء شائعة متوقعة

| العَرَض | السبب المحتمل |
|---|---|
| لا مخرجات إطلاقًا | عنوان/baud الكونسول خاطئ، أو الـ payload لم يُحمَّل في `load_addr` |
| الكيرنال يتوقف فورًا بلا لوج | `earlycon` غير مفعّل في cmdline، أو DTB لا يعرف الـ UART |
| panic في الكيرنال عند تركيب root | initrd لم يُعلن في `/chosen`، أو عقدة التخزين معطّلة والـ root غير initramfs |
| تلف DTB | تجاوز 2 MiB أو عبور حد 2 MiB أو تداخل مع الكيرنال |
| الجلسة تقول TAMPERED | الكيرنال كتب على التخزين: افحص G1/G2 وAllowlist |
| إعادة الضبط تمسح Black Box | `dram_retention` غير صحيح للجهاز؛ عدّله في الـ Profile |

## 8. traits إضافية للهواتف (v0.4)

```rust
pub struct FbInfo { pub base: u64, pub width: u32, pub height: u32, pub stride: u32, pub format: PixelFormat }
pub trait Framebuffer {
    fn info(&self) -> FbInfo;
    fn buffer(&mut self) -> &mut [u8];                 // ذاكرة الشاشة الموروثة
    fn flush(&mut self, rect: Rect) -> Result<(), FbError>;   // no-op للوحات المباشرة
}
bitflags! { pub struct Keys: u8 { const VOL_UP = 1; const VOL_DOWN = 2; const POWER = 4; } }
pub trait KeyInput { fn poll(&mut self) -> Keys; }     // قراءة فقط (T0/T1)
// F-079 (ADR-0017): قاعدة اللمس في المرحلة 0 — العتاد يبقى مرحلة 4 (19 §3)
pub struct TouchEvent { pub x: u16, pub y: u16, pub action: TouchAction, pub contact: u8 }
pub trait TouchInput { fn poll_touch(&mut self) -> Option<TouchEvent>; }  // قراءة فقط
```

ويُضاف إلى `BoardServices`: `framebuffer: Option<Box<dyn Framebuffer>>` و`keys: Option<Box<dyn KeyInput>>` و`touch: Option<Box<dyn TouchInput>>`.

**نسخة الـ stub:** الـ stub يعمل بلا مخصص (`alloc`) فيستخدم نسخة خفيفة من الواجهتين بدوال `no_alloc` يقدمها Board Package (`stub_hw()`)، لأن الـ stub لا يحمّل drivers كاملة (PT-1).
