# 23 — افتراضات العتاد (device-spec-assumed)

أي رقم أو سلوك عتاد **غير موثّق** في `docs/docs/` الأصلية يُوسم `ASSUMED`
أو `UNVERIFIED` ويعيش **في الـ profile فقط** — ممنوع في كود `crates/`
(INV-6/INV-9). هذا الملف يسجّل الافتراضات الحالية لكل جهاز ومصدرها
المطلوب للتحقق.

## qemu-virt-aarch64

| الافتراض | القيمة | الحالة | التحقق |
|---|---|---|---|
| PL011 base | 0x09000000 | MEASURED (QEMU 10.0.13) | — |
| RAM base/size | 0x40000000 / 1GiB | MEASURED | — |
| entry | 0x40080000, EL1, x0=DTB | MEASURED (P0-17) | — |
| staged DTB | 0x48000000 | MEASURED | — |
| vblk0 base | 0x0a003e00 | UNVERIFIED | أول تشغيل بـ `-device virtio-mmio` |

## qemu-riscv64-virt

| الافتراض | القيمة | الحالة | التحقق |
|---|---|---|---|
| load_addr | 0x80200000 | MEASURED (OpenSBI jump) | — |
| UART0 (ns16550) | 0x10000000 | MEASURED (banner مرئي) | — |
| RAM | 0x80000000 / 128MiB | ASSUMED (QEMU -m 128M) | `dumpdtb` |
| image_addrs | 0x84000000/0x86000000/0x87000000 | ASSUMED | أول `gl run` |
| FDT في a1 | صح | MEASURED (S2.dtb ok) | — |

## sim-usb-cdc / ghost-port-proof

كل القيم `ASSUMED` — أجهزة محاكاة؛ لا تحقق عتاد مطلوب. عند تحويلها لجهاز
حقيقي: استبدل بـ MEASURED من datasheet/DTB.

## قاعدة الترقية

1. `ASSUMED` → `UNVERIFIED` عند أول تشغيل فعلي.
2. `UNVERIFIED` → `MEASURED` مع مصدر (أمر + مخرج) في نفس commit.
3. قيمة خاطئة تظهر كـ boot-fail أو conformance FAIL — لا تُخمَّن.
