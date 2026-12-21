[English](#en) | [العربية](#ar)

<a id="en"></a>

# Security Policy

## Reporting a vulnerability

If you believe you have found a security vulnerability in GhostLoom,
please report it privately before disclosing it publicly.

Open a private security advisory on the repository, or contact the
maintainer directly. Include:

- a description of the issue and its impact;
- steps to reproduce;
- the affected component (`gl-*` crate, board package, or host tool);
- any suggested mitigation.

Do **not** open a public issue for a suspected vulnerability.

## Scope

In scope:

- the `gl-*` firmware crates and `gl-hal`/`gl-link` protocol;
- board packages under `boards/`;
- the host tools in `crates/host/` (`gl-cli`, `gl-simdev`, `xtask`);
- the profile schema and lint rules;
- the session-package and GL-Link handling paths.

Out of scope:

- vulnerabilities in the underlying hardware, vendor firmware, or the
  guest kernel;
- issues requiring physical access beyond the declared threat model
  (see [docs/09-security-model.md](docs/09-security-model.md));
- denial-of-service against the maintainer's own infrastructure;
- signature-verified boot / secure boot: image verification is
  tamper-evidence (hashes/CRC), not an authenticity proof, and a
  hardware-anchored signature chain is out of scope for v1
  (see [docs/09-security-model.md](docs/09-security-model.md), section 2.4).

## What to expect

- An acknowledgement within a reasonable time.
- A fix or mitigation plan for confirmed issues.
- Credit in the release notes if you wish.

## Supported versions

GhostLoom is pre-1.0. Security fixes are applied to the current `main`
branch; there are no long-term-support release branches yet.

---

<div dir="rtl" lang="ar">

<a id="ar"></a>

## العربية

### الإبلاغ عن ثغرة

إذا كنت تعتقد أنك وجدت ثغرة أمنية في GhostLoom، أبلغ عنها بشكل خاص قبل
الإفصاح عنها علنًا.

افتح إشعارًا أمنيًا خاصًا على المستودع، أو اتصل بالمشرف مباشرة. ضمّن:

- وصف المشكلة وأثرها؛
- خطوات إعادة الإنتاج؛
- المكوّن المتأثر (crate‏ `gl-*` أو حزمة لوحة أو أداة مضيف)؛
- أي تخفيف مقترح.

**لا** تفتح مشكلة عامة لثغرة مشتبه بها.

### النطاق

ضمن النطاق:

- crates الـ firmware‏ `gl-*` و`gl-hal`/`gl-link`؛
- حزم الألواح تحت `boards/`؛
- أدوات المضيف في `crates/host/` (`gl-cli` و`gl-simdev` و`xtask`)؛
- مخطط الـ profile وقواعد lint؛
- مسارات حزم الجلسات ومعالجة GL-Link.

خارج النطاق:

- ثغرات في العتاد نفسه أو firmware البائع أو كيرنال الضيف؛
- مشاكل تتطلب وصولًا فيزيائيًا يتجاوز نموذج التهديد المصرّح (راجع
  [docs/09-security-model.md](docs/09-security-model.md))؛
- رفض الخدمة ضد بنية المشرف التحتية نفسها؛
- الإقلاع الموثّق بالتوقيع / secure boot: تحقق الصور كشف-عبث
  (بصمات/CRC) لا إثبات أصالة، وسلسلة التوقيع المرتكزة في العتاد خارج
  النطاق في v1 (راجع القسم 2.4 في
  [docs/09-security-model.md](docs/09-security-model.md)).

### ما يمكن توقعه

- إقرار خلال وقت معقول.
- إصلاح أو خطة تخفيف للمشاكل المؤكدة.
- إسناد في ملاحظات الإصدار إذا رغبت.

### الإصدارات المدعومة

GhostLoom قبل الإصدار 1.0. تُطبَّق إصلاحات الأمان على فرع `main`
الحالي؛ ولا توجد فروع دعم طويل الأمد بعد.

</div>
