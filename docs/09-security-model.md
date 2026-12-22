[English](#en) | [العربية](#ar)

<a id="en"></a>

# 09 — Security model

GhostLoom is a boot-layer for Android devices whose primary purpose is to
give the operator full control while the device boots stock images by
default. Its security model is **defense in depth with fail-closed
defaults**: every layer refuses the dangerous case when it cannot prove
the safe one.

## 1. Threat model

**In scope:**

- A malicious or modified kernel, initramfs, or DTB supplied over GL-Link.
- Accidental writes to protected firmware regions (efuse, OTP, RPMB,
  bootloader, calibration).
- Corrupt or half-written images on the storage medium.
- A guest kernel that crashes or behaves unexpectedly.
- Unauthorized changes to the install set (which partitions may be
  written).

**Out of scope (documented limits):**

- Physical attackers with unrestricted hardware access can re-flash the
  device with vendor tools. GhostLoom does not claim to stop them.
- Side-channel or fault-injection attacks on the CPU itself.
- Malicious host software on the same trusted link — v1 assumes a
  physically trusted local link; the optional `auth` mode adds a PSK
  check but no encryption.

## 2. Layers

### 2.1 T-touch classes (`hw_touch_allowlist`)

Every hardware register or partition range the payload may touch is
classified:

- **T0** — read-only access (sensors, console input, GPIO reads).
- **T1** — write access to ranges owned by GhostLoom terminals only
  (UART transmit, console configuration).
- **T2** — write access to explicitly allowlisted ranges (framebuffer
  flush register, display controller).

There is **no T3**. The type system (`touch_class` enum) has only `T1`
and `T2`; a write outside the allowlist is not expressible. Lint rule
L-003 fails any profile that tries.

### 2.2 Guard levels (`guard.levels`)

Cumulative stages; each requires the previous.

| Level | What it does | Requirement |
|---|---|---|
| `G0` | Shadow copies of `boot`/`system` (Ghost Layer) | Always on for a session |
| `G1` | DTB rules: disable nodes, remove aliases, add reserved ranges | Declarative only |
| `G2` | Temporary write-protect on protected partitions | `capabilities.wp_temporary` |
| `G3` | Stage-2 monitor protecting storage-controller MMIO ranges; extends to DMA when an IOMMU is present | `capabilities.el2_available`, `guard.mmio_ranges` |

G2 write protection is **temporary only** — there is no permanent
protect type. If `wp_temporary` is absent the session aborts rather than
silently downgrading (lint L-007).

### 2.3 Partition policy (`install`)

- `allowed_partitions` is a subset of `{boot, init_boot, recovery}`.
  `vbmeta` and other partitions require explicit declaration.
- `forbidden_partitions` must be non-empty and include the default deny
  list (efuse-adjacent, bootloader, calibration, RPMB).
- `install-plan` performs a dry-run with the safety checks applied:
  image size vs. `max_extra_size`, battery vs. `min_battery_percent`,
  stock hash vs. `known_stock_hashes`, lock state.

### 2.4 Verification (`ghost.verify_scope`)

Before boot the payload verifies the image(s) listed in
`verify_scope` (default `boot` and `system`) against their recorded
hashes. After handoff the guest-side verifier re-checks on demand.
Results are reported as `CLEAN`, `TAMPERED`, or `VERIFY` states in
`SESSION_STATE`/`LOG_EVENT`; a `TAMPERED` result maps to `gl ci` exit
code 2.

**What this proves — and what it does not.** Hash/CRC comparison is
*tamper-evidence*, not *authenticity*: it detects that content changed
relative to a recorded baseline, but it cannot prove who produced the
content. An attacker able to modify the storage can recompute the
hashes, so this mechanism alone is not a secure-boot chain. Signature-
verified boot (a key anchored in hardware, e.g. Android Verified Boot)
is **out of scope for v1**; the host-side release pipeline does sign
artifacts with RSA-SHA256 (`scripts/sign.sh`, `scripts/verify.sh`,
test keys in `keys/`), which covers release integrity, not on-device
boot authentication.

### 2.5 Black Box and session packages

- The Black Box records session events, I/O trace records, and the
  crash timeline into a retained region. `warm_reboot_survive` keeps it
  across warm resets **only if** `capabilities.dram_retention` is true.
- `.ghost` session packages record `manifest.yaml` + `images/` +
  `events.log` for offline review (`gl session show`, `gl blackbox`,
  `gl companion`, `gl duel`).

### 2.6 GL-Link link security

- Framing: COBS + `0x00` delimiter + CRC32C over every frame.
- Optional `auth` flag: PSK-based per-frame HMAC after `HELLO`.
- No encryption in v1 — do not expose the link on untrusted networks.
- No GL-Link message bypasses the guards; there is no "write-enable"
  opcode.

## 3. Fail-closed behavior

| Situation | Result |
|---|---|
| Profile missing a required capability for a requested guard level | Session aborts with `EGUARD` |
| Image hash mismatch during verify | `TAMPERED`; no handoff |
| Image incomplete at session close | Safe corner — no S8 handoff |
| `UNVERIFIED` tags present | Maturity capped below `tested` (L-013) |
| Write to a forbidden range | Refused; logged as TAMPERED attempt |
| `install-plan` to a forbidden partition | Refused before any write |

## 4. Promotion path

There is no host command that promotes an experimental board to a
shipping state without confirmation. Maturity is a property of the
**profile** (`experimental`/`tested`/`verified`), advanced only by
documentation and reproduction — see
[docs/06-device-profile-reference.md](06-device-profile-reference.md#maturity).

`gl install-plan` is a dry-run tool; it never writes to the device. The
actual flash path is the vendor's or a separately reviewed mechanism.

## 5. What GhostLoom does not guarantee

- Integrity of the underlying storage medium (bad blocks, wear).
- Confidentiality of data passing through the link (no encryption).
- Protection against a fully compromised host on the same link.
- Correctness of vendor firmware outside the declared profile scope.
- Authenticity of boot images or storage contents: verification is
  tamper-evidence (hashes/CRC), not a signature chain; secure boot is
  out of scope for v1 (see section 2.4).

---

<div dir="rtl" lang="ar">

<a id="ar"></a>

## العربية

GhostLoom هو طبقة إقلاع لأجهزة Android هدفها الأساسي منح المشغّل تحكمًا
كاملًا بينما تقلع الصور الأصلية افتراضيًا. نموذج أمانها هو **دفاع في
العمق مع افتراضيات تُغلق عند الفشل**: كل طبقة ترفض الحالة الخطرة عندما
لا تستطيع إثبات الآمنة.

### 1. نموذج التهديد

**ضمن النطاق:**

- كيرنال أو initramfs أو DTB خبيث أو معدّل يُقدَّم عبر GL-Link.
- كتابات عرضية إلى مناطق firmware محمية (efuse وOTP وRPMB ومحمّل
  الإقلاع والمعايرة).
- صور فاسدة أو نصف مكتوبة على وسيط التخزين.
- كيرنال ضيف ينهار أو يتصرف بشكل غير متوقع.
- تغييرات غير مصرّح بها على مجموعة التثبيت (أي الأقسام قد تُكتب).

**خارج النطاق (حدود موثقة):**

- مهاجمون فيزيائيون بوصول عتادي غير مقيد يستطيعون إعادة كتابة الجهاز
  بأدوات البائع. لا يدّعي GhostLoom إيقافهم.
- هجمات القنوات الجانبية أو حقن الأعطال على المعالج نفسه.
- برمجيات مضيف خبيثة على الرابط الموثوق نفسه — v1 يفترض رابطًا محليًا
  موثوقًا فيزيائيًا؛ وضع `auth` الاختياري يضيف فحص PSK بلا تشفير.

### 2. الطبقات

#### 2.1 أصناف لمس العتاد T (`hw_touch_allowlist`)

كل نطاق سجل عتادي أو قسم يجوز للحمولة لمسه مُصنَّف:

- **T0** — وصول للقراءة فقط (حساسات وإدخال كونسول وقراءات GPIO).
- **T1** — كتابة إلى نطاقات طرفيات GhostLoom فقط (إرسال UART وتكوين
  الكونسول).
- **T2** — كتابة إلى نطاقات مدرجة صراحة في الـ allowlist (سجل تحديث
  framebuffer ومتحكم العرض).

**لا يوجد T3**. نظام الأنواع (enum‏ `touch_class`) يحوي `T1` و`T2`
فقط؛ الكتابة خارج الـ allowlist غير قابلة للتعبير. القاعدة L-003 تفشل
أي profile يحاول ذلك.

#### 2.2 مستويات الحراسة (`guard.levels`)

مراحل تراكمية؛ كل منها يتطلب السابقة.

| المستوى | ما يفعله | المتطلب |
|---|---|---|
| `G0` | نسخ شادو لـ `boot`/`system` (طبقة Ghost) | مفعّل دائمًا للجلسة |
| `G1` | قواعد DTB: تعطيل عقد وإزالة أسماء مستعارة وإضافة نطاقات محجوزة | تصريحي فقط |
| `G2` | حماية كتابة مؤقتة على الأقسام المحمية | `capabilities.wp_temporary` |
| `G3` | مراقب Stage-2 يحمي نطاقات MMIO لمتحكم التخزين؛ يمتد إلى DMA عند وجود IOMMU | `capabilities.el2_available` و`guard.mmio_ranges` |

حماية الكتابة في G2 **مؤقتة فقط** — لا يوجد نوع حماية دائم. إذا غاب
`wp_temporary` تُجهض الجلسة بدل التخفيض الصامت (lint L-007).

#### 2.3 سياسة الأقسام (`install`)

- `allowed_partitions` مجموعة جزئية من `{boot, init_boot, recovery}`.
  تتطلب `vbmeta` والأقسام الأخرى تصريحًا صريحًا.
- `forbidden_partitions` يجب أن تكون غير فارغة وتتضمن قائمة المنع
  الافتراضية (المجاورة لـ efuse والمحمّل والمعايرة وRPMB).
- `install-plan` يجري تشغيلًا تجريبيًا مع تطبيق فحوص السلامة: حجم
  الصورة مقابل `max_extra_size`، والبطارية مقابل
  `min_battery_percent`، وبصمة الأصل مقابل `known_stock_hashes`،
  وحالة القفل.

#### 2.4 التحقق (`ghost.verify_scope`)

قبل الإقلاع يتحقق الحمولة من الصورة/الصور المدرجة في `verify_scope`
(الافتراضي `boot` و`system`) مقابل بصماتها المسجلة. بعد التسليم يعيد
متحقق جهة الضيف الفحص عند الطلب. تُبلَّغ النتائج كحالات `CLEAN` أو
`TAMPERED` أو `VERIFY` في `SESSION_STATE`/`LOG_EVENT`؛ وتُترجم نتيجة
`TAMPERED` إلى كود خروج `gl ci` رقم 2.

**ما يثبته هذا — وما لا يثبته.** مقارنة الـ hash/CRC هي **كشف عبث**
(tamper-evidence) لا **إثبات أصالة** (authenticity): تكشف أن المحتوى
تغيّر عن خط أساس مسجل، لكنها لا تستطيع إثبات من أنتج المحتوى. مهاجم
قادر على تعديل التخزين يستطيع إعادة حساب البصمات، لذا هذه الآلية وحدها
ليست سلسلة secure boot. إقلاع موثّق بالتوقيع الرقمي (مفتاح مرساة في
العتاد، مثل Android Verified Boot) **خارج نطاق v1**؛ أما خط أنابيب الإصدارات على المضيف فيوقّع القطع بـ
RSA-SHA256 (`scripts/sign.sh`
و`scripts/verify.sh` ومفاتيح الاختبار في `keys/`) — وهذا يغطي سلامة
الإصدار لا توثيق الإقلاع على الجهاز.

#### 2.5 الصندوق الأسود وحزم الجلسات

- يسجّل الصندوق الأسود أحداث الجلسة وسجلات I/O وtimeline العطل في
  منطقة محتفظ بها. يحافظ `warm_reboot_survive` عليها عبر إعادات الضبط
  الدافئة **فقط إذا** كان `capabilities.dram_retention` صحيحًا.
- تسجّل حزم جلسات `.ghost` ملف `manifest.yaml` + `images/` +
  `events.log` للمراجعة دون اتصال (`gl session show` و`gl blackbox` و
  `gl companion` و`gl duel`).

#### 2.6 أمان رابط GL-Link

- التأطير: COBS + فاصل `0x00` + CRC32C على كل إطار.
- علم `auth` اختياري: HMAC لكل إطار بمفتاح PSK بعد `HELLO`.
- لا تشفير في v1 — لا تُعرِّض الرابط على شبكات غير موثوقة.
- لا رسالة في GL-Link تتجاوز الحراس؛ لا يوجد opcode «تفعيل الكتابة».

### 3. سلوك الإغلاق عند الفشل

| الحالة | النتيجة |
|---|---|
| Profile يفتقر قدرة مطلوبة لمستوى حارس مطلوب | الجلسة تُجهض بـ `EGUARD` |
| عدم تطابق بصمة الصورة أثناء التحقق | `TAMPERED`؛ لا تسليم |
| صورة غير مكتملة عند إغلاق الجلسة | ركن آمن — لا تسليم S8 |
| وسوم `UNVERIFIED` موجودة | النضج محدود دون `tested` (L-013) |
| كتابة إلى نطاق ممنوع | مرفوضة؛ تُسجَّل كمحاولة TAMPERED |
| `install-plan` إلى قسم ممنوع | مرفوضة قبل أي كتابة |

### 4. مسار الترقية

لا يوجد أمر مضيف يرقّي لوحة تجريبية إلى حالة توزيع دون تأكيد. النضج
خاصية **الـ profile** (`experimental`/`tested`/`verified`) ولا يتقدم
إلا بالتوثيق وإعادة الإنتاج — راجع
[docs/06-device-profile-reference.md](06-device-profile-reference.md).

`gl install-plan` أداة تشغيل تجريبي؛ لا تكتب على الجهاز أبدًا. مسار
الفلاش الفعلي هو مسار البائع أو آلية مراجَعة منفصلة.

### 5. ما لا يضمنه GhostLoom

- سلامة وسيط التخزين نفسه (كتل تالفة وبلى).
- سرية البيانات المارة عبر الرابط (لا تشفير).
- الحماية من مضيف مخترق كليًا على الرابط نفسه.
- صحة firmware البائع خارج نطاق الـ profile المصرّح.
- أصالة صور الإقلاع أو محتوى التخزين: التحقق كشف-عبث (بصمات/CRC) لا
  سلسلة توقيع؛ وsecure boot خارج النطاق في v1 (راجع القسم 2.4).

</div>
