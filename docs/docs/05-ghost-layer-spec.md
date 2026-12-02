# 05 — مواصفة Ghost Layer (v0.3)

الكلمات «يجب / ينبغي / يجوز» = MUST / SHOULD / MAY. تحل هذه المواصفة محل مسودة C السابقة. القرارات: ADR-0002 (Rust)، ADR-0005 (طبقة RAM وGuards)، ADR-0008 (LZ4).

## 1. النطاق

Ghost Layer طبقة copy-on-write في الذاكرة تفصل الـ Guest عن Backing Device الذي يبقى للقراءة فقط. تعرّف هذه الوثيقة: أنماط التعريض، تخطيط الذاكرة، دلالات I/O، الطبقات والنقاط، دورة الحياة، الامتلاء، التحقق والتصدير، الواجهة (Rust)، والإعدادات. الحراسة (Guard) في `06`.

## 2. الأهداف وغير الأهداف

**أهداف:** (1) لا كتابة على Backing محمي أثناء الجلسة (إلا Promote). (2) دلالات أجهزة كتل متوقعة. (3) فشل آمن. (4) اختبار كامل على المضيف. (5) تنسيق ذاكرة يمكنه النجاة من إعادة الضبط الدافئة حيث يدعم العتاد.

**غير أهداف:** حماية من Secure World أو المعالجات المساندة، محاكاة أداء التخزين، حماية سجلات عتاد (يغطيها `06`).

## 3. أنماط التعريض (Exposure)

الـ payload لا يبقى فعّالًا بعد تسليم الكيرنال إلا مع GRM. لذلك ثلاثة أنماط:

| النمط | الفكرة | ما يحتاجه الـ Guest | الحماية | المرحلة |
|---|---|---|---|---|
| **M0 Hidden** | التخزين يُخفى؛ الـ root من initramfs أو الشبكة | لا شيء | عالية للكتابات العادية وتعتمد على G1 | 1 |
| **M1 Materialized** | أقسام مختارة (ضمن الميزانية) تُنسخ كاملة إلى الذاكرة وتُعرَّض كمناطق محجوزة | ramdisk أو pmem قياسي حسب دعم الكيرنال (UNVERIFIED) | عالية: الأصل غير ظاهر للـ Guest | 3 |
| **M2 Ghost-blk** | جهاز كتل افتراضي يتواصل مع GRM بحلقة ذاكرة مشتركة وإشعار HVC | وحدة kernel `ghost-blk` (من `guest/`) | الأعلى مع G3، ويدعم أحجامًا تفوق الذاكرة مع Remote Ghost | 4 |

في M0 وM1 الطبقة تخدم عمليًا مرحلة التحضير وتحمي Backing بإخفائه؛ المنطق الكامل لـ copy-on-write يُستخدم بالكامل في M1 (للـ materialize) وM2 (للطلبات الحية). **M2 يتطلب GRM مقيمًا.**

> **حالة التنفيذ (QEMU bring-up):** M2 نُفّذ كخدمة HVC داخل GRM (`ghost_qemu`، docs/06 §4)؛ وM1 يُنسخ نطاق Backing المحدد إلى نافذة RAM مرئية للضيف عبر الـ mailbox نفسه أثناء S7 ثم يُعلَن `reserved-memory`/`no-map` — متحقق e2e على `qemu --el2` بجلسة `--exposure m1` (نسخ 256 كتلة + تحقق الضيف من الأنماط). جانب الضيف من M2 منفَّذ كـ `guest/ghost-kernel`: كيرنال bring-up يملك تعريف `ghost-blk` (`BlockRead` عبر الـ HVC mailbox) ويُركِّب عليه نظام ملفات FAT للقراءة فقط عبر `gl-fs` — verified e2e على `qemu --el2` (list/lookup/read + كتابة COW وقراءتها راجعة). اختيار الأقسام من الـ Profile بدل نطاق اللوحة الثابت يأتي مع التخزين الحقيقي، والـ ring+notify transport نُفّذ في ABI v2 (docs/06 §4: 32 خانة + `F_PUMP` doorbell) ويستخدمه `ghost-kernel` لدفعات القراءة، و`F_PROMOTE` يكتب العرض المدموج على الـ backing (RAM على QEMU — نظير المستوى-2) مع تحقق rollback→backing-fallthrough.

## 4. تخطيط الذاكرة والترويسة

تُحجز منطقة Shadow Store من أعلى الذاكرة وتُعلن للكيرنال `reserved-memory` بـ `no-map`.

| المنطقة | المحتوى |
|---|---|
| Header (4 KiB) | ترويسة ثابتة تصف المناطق |
| Block Map | جدول مفتاحه LBA، بأرقام فهرس لا مؤشرات (لتبقى صالحة بعد إعادة الضبط) |
| Log Ring | الصندوق الأسود وأحداث الجلسة |
| Data Pages | صفحات الكتل (قد تكون مضغوطة LZ4) |

**حقول الترويسة:**

| الحقل | الحجم | الوصف |
|---|---|---|
| `magic` | 8 | قيمة ثابتة للتعرف على المنطقة |
| `version` | 4 | نسخة التنسيق |
| `flags` | 4 | warm_survive، compressed، dirty_shutdown |
| `block_shift` | 4 | حجم الكتلة = 2^block_shift (الافتراضي 12 = 4 KiB) |
| `map_off`, `log_off`, `data_off` | 8×3 | إزاحات المناطق |
| `region_size` | 8 | الحجم الكلي |
| `session_id` | 16 | UUID الجلسة |
| `generation` | 8 | يزيد مع كل commit للترويسة |
| `crc32c` | 4 | على الترويسة كلها |

**مدخل Block Map (16 بايت):** `lba` (8) + `slot` (4) + `flags` (2) + `gen` (2). العلامات: DIRTY، ZERO (تُقرأ أصفارًا بلا صفحة)، DISCARDED، COMPRESSED. الكلفة ≈ 0.4% من حجم البيانات المكتوبة (16 بايت لكل كتلة 4 KiB).

**الضغط:** LZ4 (ADR-0008) لكل صفحة؛ إن لم يوفّر الضغط ما لا يقل عن ربع الصفحة تُخزَّن خامًا.

**النجاة من إعادة الضبط الدافئة:** عند الإقلاع التالي يتحقق GhostLoom من `magic` و`crc32c`؛ إن صحّت تُعرض استعادة الطبقة، وإلا تُصفَّر المنطقة. تتطلب الخاصية `dram_retention: true` في الـ Profile ومختبرة على العتاد؛ لا تُفترض أبدًا.

## 5. دلالات الإدخال والإخراج

| العملية | السلوك |
|---|---|
| Read | إن وُجدت الكتلة في Block Map تُخدَّم من Shadow Store (أو أصفارًا إن ZERO/DISCARDED)؛ وإلا تُقرأ من Backing وتُحفظ في الكاش |
| Write (كتلة كاملة) | صفحة جديدة أو استبدال الموجودة، وتسجيل في Block Map؛ لا يصل شيء لـ Backing |
| Write (جزئية) | read-modify-write على الكتلة الكاملة |
| Flush / FUA | يُعاد النجاح بعد اكتمال تحديث الذاكرة؛ **لا يُمرَّر لـ Backing أبدًا** |
| Discard / Write-zeroes | وسم الكتل DISCARDED أو ZERO بلا صفحات؛ لا يُمرَّر شيء لـ Backing |
| Secure erase | يُعامل كـ Discard داخل الشادو مع تحذير بأنه لم يُنفَّذ على العتاد |
| الذرّية | الكتابة على كتلة واحدة ذرّية؛ متعددة الكتل ليست ذرّية |
| الأخطاء | فشل قراءة Backing يُعاد كخطأ I/O ويُسجَّل؛ فشل حجز صفحة يتبع `on_full` |

الترتيب: read-your-writes دائمًا، والكتابات تُرتَّب بحسب وصولها.

## 6. الطبقات والنقاط والفروع

الطبقة سلسلة طبقات (layer chain): كل Checkpoint يجمّد الطبقة الحالية ويبدأ طبقة جديدة. القراءة تمر من الأعلى إلى الأسفل ثم Backing. `rollback` يُسقط الطبقات الأعلى. **Branch** هو تفريع سلسلة من Checkpoint بطبقة جديدة مستقلة (للمقارنة أو تجربة بدائل). كلفة الذاكرة تتزايد مع عدد الطبقات ويجب أن يعرضها `stats`.

## 7. دورة حياة الجلسة

| الحالة | المعنى | الانتقال |
|---|---|---|
| INIT | تحميل الـ Profile وPre-flight | ARMED أو ABORT |
| ARMED | تفعيل Guards وPre Verify | RUNNING |
| RUNNING | الـ Guest يعمل | EXITED أو CRASHED أو FULL |
| CRASHED | انهيار/Watchdog: حفظ السجل وCrash Card | VERIFY |
| EXITED | خروج منظم | VERIFY |
| FULL | امتلاء الطبقة | حسب `on_full` |
| VERIFY | Post Verify | CLEAN أو TAMPERED |
| CLEAN / TAMPERED | نهائية. TAMPERED تمنع Promote وتنبّه المطور | — |

## 8. الامتلاء والأخطاء

| `on_full` | السلوك |
|---|---|
| `snapshot-abort` (الافتراضي) | إيقاف آمن وحفظ Snapshot لوسيط خارجي إن وُجد وتسجيل السبب |
| `enospc` | خطأ كتابة للـ Guest كأن القرص ممتلئ (آمن للعتاد لكنه قد يغيّر التجربة) |
| `compress` | ضغط الصفحات الأقدم ثم سياسة أخرى إن لم يكفِ |
| `spill-remote` | تفريغ الفائض إلى Remote Ghost إن كان متصلًا |

**يجب** ألا تسمح أي سياسة بتفريغ الفائض على Backing Device داخلي. CRC خاطئ في الترويسة = تصفير مع تنبيه. تلف Block Map (CRC لكل مجموعة مدخلات) = إيقاف الجلسة.

## 9. التحقق والتصدير

**Pre/Post Verify:** (1) قبل الجلسة: CRC32C (وSHA-256 اختياريًا) لكل قسم محمي، تُحفظ في manifest على المضيف ونسخة في Black Box. (2) بعد الجلسة: إعادة القراءة والمقارنة. (3) أي اختلاف = TAMPERED مع رقم أول كتلة مختلفة. `verify_scope` يضبط الأقسام (الحساسة دائمًا: bootloader وboot وvendor).

**التصدير:** الوجهات المسموحة usb-mass-storage وnetwork (مصادَق عليها) وserial. أي جهاز `internal: true` في الـ Profile مرفوض. الـ Snapshot يحوي الترويسة والـ Block Map والصفحات والـ manifest، وتوقيع Ed25519 اختياري.

## 10. الواجهة (Rust)

```rust
// gl-hal: الواجهة المتاحة لـ gl-ghost
pub trait BlockRead {
    fn block_size(&self) -> u32;
    fn num_blocks(&self) -> u64;
    fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), BlkError>;
}
// BlockWrite خلف feature `write` ولا يُستخدم إلا في gl-promote (تنفذه drivers فقط)
pub trait BlockWrite: BlockRead {
    fn write_blocks(&mut self, lba: u64, data: &[u8]) -> Result<(), BlkError>;
    fn flush(&mut self) -> Result<(), BlkError>;
}

// gl-ghost
pub struct GhostConfig {
    pub block_shift: u8,          // 12 = 4 KiB
    pub ram_budget: usize,
    pub on_full: OnFull,
    pub compress: bool,
    pub warm_survive: bool,
}

pub struct GhostLayer<B: BlockRead> { /* داخلي */ }

impl<B: BlockRead> GhostLayer<B> {
    /// `region`: شريحة فوق الذاكرة المحجوزة (يبنيها gl-runtime)
    pub fn new(backing: B, region: &mut [u8], cfg: GhostConfig) -> Result<Self, GhostError>;
    pub fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), GhostError>;
    pub fn write(&mut self, lba: u64, data: &[u8]) -> Result<(), GhostError>;
    pub fn discard(&mut self, lba: u64, nblk: u64) -> Result<(), GhostError>;
    pub fn flush(&mut self) -> Result<(), GhostError>;       // لا يمسّ Backing
    pub fn checkpoint(&mut self, name: &str) -> Result<CheckpointId, GhostError>;
    pub fn rollback(&mut self, id: CheckpointId) -> Result<(), GhostError>;
    pub fn branch(&mut self, from: CheckpointId) -> Result<BranchId, GhostError>;
    pub fn export<S: ExportSink>(&self, sink: &mut S) -> Result<(), GhostError>;
    pub fn stats(&self) -> GhostStats;
}
```

**الضمان بنظام الأنواع:** `GhostLayer` عامّ على `B: BlockRead` فقط، فلا يوجد مسار تعبير للكتابة على Backing داخل `gl-ghost`. استخدام `BlockWrite` محصور في `gl-promote` ويتطلب `PromoteToken` لا يُنشأ إلا بعد تأكيد المطور (`06` قسم 7). يتحقق CI من ذلك (`14`).

## 11. الإعدادات (`ghost.*` في الـ Profile)

| المفتاح | الافتراضي | الوصف |
|---|---|---|
| `layer` | ram-cow | نوع الطبقة |
| `block_size` | 4KiB | قوة 2 بين 512B و64KiB |
| `ram_budget` | 25% | حصة الذاكرة |
| `exposure` | M0 | M0 أو M1 أو M2 |
| `guard_levels` | [G0, G1] | المستويات المفعّلة |
| `on_full` | snapshot-abort | سياسة الامتلاء |
| `compress` | false | ضغط LZ4 |
| `warm_reboot_survive` | false | يتطلب `dram_retention` |
| `verify_scope` | [boot, system] | الأقسام المفحوصة |
| `export_snapshot` | usb | وجهات التصدير |

## 12. الملاحظة والمراقبة

عدّادات: reads، writes، read_hits_shadow، read_misses، pages_used، map_entries، compress_ratio، blocked_write_attempts، layers. أحداث سطرية `key=value` في Log Ring:

```
t=1203 ev=write lba=2048 n=8 stage=kernel
t=1207 ev=full_warning used_pct=92
t=1210 ev=blocked_write dev=emmc0 lba=0 src=guard
```

## 13. الميزات المتقدمة المرتبطة بالطبقة

التفاصيل الكاملة والمراحل في `12-features-catalog.md`:

- **Chaos Mode:** حقن أخطاء قراءة/كتابة، تأخير، كتابات ممزقة، قطع تيار مُحاكى، قلب بتات داخل الذاكرة فقط (ملف `chaos.yaml`).
- **I/O Trace & Replay:** تسجيل (الزمن، LBA، الحجم، المرحلة، المصدر) وإعادة تشغيله لإعادة إنتاج مشكلة.
- **Wear Estimator:** تقدير الكتابات الفعلية على الفلاش بمعامل write amplification من الـ Profile. تقديري.
- **Page Elision:** صفحات صفرية بعلامة ZERO وdedup بتجزئة المحتوى.
- **Remote Ghost:** تخزين الطبقة/الفائض على المضيف عبر الشبكة والذاكرة ككاش.
- **Tethered Persistence:** حفظ دوري على USB خارجي.
- **Heartbeat Dead-man Switch:** إنهاء الجلسة آليًا عند انقطاع إشارات المضيف.
- **Promote:** كتابة فعلية مراقبة (المستوى 2): Verify نظيف، نسخة احتياطية كاملة على وسيط خارجي، تأكيد صريح، قراءة راجعة. وحدة `gl-promote` فقط.

## 14. الاختبار والمطابقة

Roundtrip عشوائي مقابل نموذج مرجعي، كتابات جزئية وRMW، Discard وZero، كل سياسة امتلاء، Flush لا يغيّر Backing الوهمي، الترويسة والنجاة (قطع، CRC خاطئ)، اختبار سلبي (كتابة متعمدة على Backing وهمي يجب أن ترصدها Verify)، Fuzz لتسلسلات I/O ومدخلات Profile، اختبارات الخصائص (read-your-writes، idempotence للـ Discard، rollback يعيد الحالة السابقة بالضبط). يعمل كله على المضيف أولًا.

## 15. أهداف أداء أولية (تحتاج قياسًا)

بحث Block Map بمتوسط O(1)؛ كلفة الذاكرة ≈ 0.4% من البيانات المكتوبة؛ قراءة كتلة من الشادو = بحث + نسخ ذاكرة فقط؛ زمن Verify يتناسب مع حجم الأقسام ويُعرض تقدير له قبل البدء؛ Rollback = إسقاط طبقات دون إعادة تحميل الصور.

## 16. أسئلة مفتوحة

انظر `16`: O-01 (تعريض Ghost-blk لأنظمة بكيرنال ثابت)، O-02 (كفاية ramdisk/pmem لـ M1)، O-04 (بروتوكول Remote Ghost)، O-06 (معاملات Wear Estimator).

## 17. ملاحظة الهواتف (v0.4)

على الهواتف: **M0** يخدم تجارب الكيرنال مع initramfs منذ المرحلة 1 بلا driver تخزين أصلًا (فلا مسار كتابة). تشغيل أندرويد كاملًا تحت الحماية يحتاج **M2 وG3** (المرحلة 4) أو M1 لأقسام صغيرة، ويرتبط بالسؤال O-01 (وحدات الكيرنال في الأنظمة ذات الكيرنال الثابت). Pre/Post Verify على الجهاز يتطلب driver قراءة لـ UFS/eMMC (المرحلة 3)، وقبلها يُجرى التحقق من المضيف أو على لوحة QEMU.
