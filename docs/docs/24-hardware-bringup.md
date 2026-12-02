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

## 4. قواعد

- لا تدّعِ `verified on hardware` قبل تشغيل conformance على العتاد نفسه.
- أي حقيقة عتاد جديدة تُوسم UNVERIFIED حتى تُقاس، ثم MEASURED + مصدر.
- سلوك مختلف عن المحاكي ⇒ سجّله في `docs/docs/16` §3 (تعارض موثّق).
