# 24 — إحضار جهاز حقيقي (hardware-bringup)

عندما يصل الجهاز الفعلي (Phase 3+): نفس الـ profile + BSP + conformance —
لا يتغير الـ core. الخطوات:

## 1. القياس الأول (بدون GhostLoom)

- console: إن كان UART، قِس base/baud من
  `dumpdtb`/`/proc/iomem`/datasheet → حدّث `console.primary` في profile.
- RAM: من DTB `/memory` → `memory.ram`.
- entry/EL/MMU: من سلوك الـ bootloader السابق (kexec/dump).

## 2.Build + أول إقلاع

```bash
cargo xtask build --board <name>           # firmware
cargo xtask qemu --board <name>            # إن كان qemu sim أولًا
# على العتاد: حمّل الـ payload عبر الأداة المناسبة، وراقب console
```

المتوقع لو الافتراض **صح**: banner `GhostLoom payload up` ثم
`S2.dtb ok` ثم جلسة GL-Link.
لو **غلط**: لا banner (console base/kind خطأ)، panic في
`hw_touch_allowlist` (MMIO خارج القائمة)، أو `S2.dtb` فشل (RAM/DTB خاطئ).

## 3. conformance على العتاد

```bash
cargo xtask conformance --device <name>    # نفسه — QEMU أو HIL
```

- C-01/C-02/C-04 يجب أن تمر على العتاد كما على المحاكي.
- C-03/C-06…C-11 تُفعَّل حسب `capabilities`/`storage`/`guard_levels`
  المعلنة — أضفها للـ profile فقط عندما تكون الميزة موجودة فعلًا.

## 3.5 USB على العتاد

- **USB device enumeration + CDC-ACM transport: Done, pending hardware
  verification.** التنفيذ موجود (`gl-link/src/transport.rs`: `usb:` و
  `usb-cdc:` على `/dev/ttyACM*`، و`usb:` على PTY للمحاكاة) ويعمل
  end-to-end على `sim-usb-cdc` (الجهاز C في conformance matrix).
- المتبقي هو التحقق على عتاد USB حقيقي: توصيل gadget CDC-ACM فعلي،
  اكتشاف الـ enumeration من النواة، واستقرار النقل تحت الحمل.
  لا تُوسم `verified on hardware` قبلها (قاعدة §4).

## 4. سلوكيات مقاسة على QEMU — كلها ASSUMED

كل سلوك في الـ drivers/الـ BSP ضُبط بقياس على **محاكي QEMU** (أو نموذج
`gl-simdev`). هذه المقاييس **افتراضات** لا حقائق عتاد: المتحكمات الحقيقية
(مثل Arasan EMMC2 في BCM2711، أو UART غير ns16550، أو SD/eMMC controller
بمراجعة register map مختلفة) قد تختلف في offsets أو التسلسل أو التفاوض.
قبل اعتبار أيٍّ منها صحيحًا على جهاز فعلي:

| # | السلوك المقاس على QEMU | الافتراض | خطوة التحقق على العتاد |
|---|---|---|---|
| 1 | virtio-mmio يتحدث **v2 (modern)**؛ QEMU يفرض legacy v1 افتراضيًا ويُعطَّل بـ `virtio-mmio.force-legacy=off` | درايفر virtio-mmio في `gl-drivers` يفترض ABI.modern v2 | اقرأ سجل `VERSION` (offset 0x14) على متحكم الجهاز: إن رجع 0x1 فالجهاز legacy — فعّل التفاوض المناسب أو وثّق الفرق في profile |
| 2 | عناوين virtio-mmio slots: `0x0a003e00` (aarch64 virt) / `0x10008000` (riscv64 virt) — يوزّعها QEMU | `storage.base` في profile يطابق ما رصده QEMU | خذ العنوان من DTB `/soc/virtio_mmio@…` على الجهاز — لا تفترض ترتيب QEMU |
| 3 | UART = **ns16550** (سجلات بايت-ببايت: THRE عبر LSR+0x05) على الأجهزة الوهمية | `Uart::putc`/`getc` في firmware يفترضان خريطة 16550 | حدّد نوع UART من DTB/datasheet: PL011 / DesignWare / 16550 — كلٌّ له register map مختلف؛ عدّل driver أو علّم قدرة بديلة |
| 4 | SDHCI @ `0xFE300000` على `raspi4b` مع **CSD v2/SDHC** (صورة >2GiB)؛ ≤2GiB يتفاوض SDSC/CSD v1 الذي **لا يفكّه** الدريفر | `crates/gl-drivers/src/sdhci.rs` يفترض تسلسل PIO وCSD v2 | على العتاد: (أ) تأكد أن المتحكم SDHCI فعليًا لا eMMC مخصص (Arasan EMMC2 يدعم SDIO لكن مساره مختلف)؛ (ب) اقرأ `SDHC_HOST_VERSION`/`CAPABILITIES`؛ (ج) تحقق منISION/tuning ( tuning loop قد يكون إلزاميًا للـ SDR50/DDR50)؛ (د) اختبر SDSC (<2GiB) إن كان مدعومًا |
| 5 | تسلسل أوامر SDHCI PIO (command → response → data state machine) | كما في `sdhci.rs` — مضبوط على نموذج QEMU SDHCI | راقب على العتاد: زمن استجابة controller، متطلبات tuning، سلوك CRC/timeouts — الاختلافات تُسجَّل في `docs/docs/16` §3 |
| 6 | الدخول: aarch64 `-kernel` يدخل عند EL1h/EL2 حسب الجهاز؛ `raspi4b` يدخل EL3 (stub ينزل)؛ riscv64 يدخل **S-mode عبر OpenSBI** (`sstatus.SIE` + قفز بنفس الامتياز، `a0=hartid`, `a1=dtb`) | `jump_to_guest`/`safe_halt` في `gl-runtime` مبنيان على هذه الملاحظة | على العتاد: قِس امتياز الدخول الفعلي (EL/Privilege) من سلوك الـ bootloader — U-Boot/BootROM قد تدخل M-mode أو S-mode أو EL2؛ عدّل handoff إن اختلف |
| 7 | عناوين `image_addrs` (kernel/dtb/initrd) + مواضع الذاكرة في profile | ASSUMED/UNVERIFIED في `boards/*/profile.yaml` | من `/memory` في DTB الحقيقي ومن خريطة ذاكرة datasheet — لا تنسخ قيم QEMU |
| 8 | `machine_dtb`/`dumpdtb` يُنتج FDT متوافقًا مع ما يتوقعه firmware | `dumpdtb:true` في sim-device.yaml؛ على raspi4b الـ FDT مضمّن في `.machine_dtb` | قارن FDT الجهاز (`/proc/device-tree` أو `dumpdtb` من U-Boot) بالبنية التي يفكّها `S2.dtb` — اختلاف أسماء/خصائص الذاكرة/الإقلاع يوثَّق |

> القاعدة: أي سلوك أعلاه يبقى **ASSUMED** حتى يُقاس على العتاد ويُوسم
> `MEASURED` + مصدر (INV-9). لا تُعلّم `verified on hardware` قبل تشغيل
> conformance على الجهاز نفسه (§3).

## 5. قواعد

- لا تدّعِ `verified on hardware` قبل تشغيل conformance على العتاد نفسه.
- أي حقيقة عتاد جديدة تُوسم UNVERIFIED حتى تُقاس، ثم MEASURED + مصدر.
- سلوك مختلف عن المحاكي ⇒ سجّله في `docs/docs/16` §3 (تعارض موثّق).
