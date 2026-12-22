---
title: GhostLoom - Rust no_std bootloader payload
description: GhostLoom is a Rust no_std bootloader payload with RAM-only checkpoints, rollback and I/O trace and replay. Verified on simulators.
---

[English](#en) | [العربية](#ar)

<a id="en"></a>

# GhostLoom

GhostLoom is an open-source bootloader payload written in Rust (`no_std`).
It runs after the stock bootloader, checks the inherited hardware state,
and hands control to a guest kernel.

## Features

- RAM-only checkpoints and rollback
- I/O trace and replay
- `gl` command-line tool and a device simulator

All verification so far is on simulators.

[Source code on GitHub](https://github.com/mohammed-abdelghani/bootloader_ghostloom_base)

<div dir="rtl" lang="ar">

<a id="ar"></a>

## GhostLoom بالعربي

GhostLoom حمولة إقلاع مفتوحة المصدر مكتوبة بلغة Rust (`no_std`). تعمل بعد محمّل الإقلاع الأصلي، وتفحص حالة العتاد الموروثة، ثم تسلّم التحكم لنواة الضيف.

### الميزات

- نقاط تفتيش واسترجاع في الذاكرة فقط (RAM)
- تتبّع وإعادة تشغيل عمليات الإدخال والإخراج
- أداة سطر الأوامر `gl` ومحاكي جهاز

كل التحقق حتى الآن تم على المحاكيات.

[الشيفرة المصدرية على GitHub](https://github.com/mohammed-abdelghani/bootloader_ghostloom_base)

</div>
