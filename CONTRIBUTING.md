[English](#en) | [العربية](#ar)

<a id="en"></a>

# Contributing

Contributions to GhostLoom are welcome. This document describes how to
set up the repository, the conventions the code follows, and what a
reviewable change looks like.

## Setup

Requirements: a recent stable Rust toolchain (see
[`rust-toolchain.toml`](rust-toolchain.toml)) and the `aarch64`/`riscv64`
targets for firmware builds. Host tools build for the host triple.

```
cargo build --workspace
cargo test --workspace
```

For QEMU runs see [docs/03-building.md](docs/03-building.md); for the
development workflow see [docs/04-development.md](docs/04-development.md).

## Code conventions

- `no_std` in the core crates; hardware access only through `gl-hal`
  traits. Board-specific code lives in `boards/`.
- No `unsafe` outside well-defined boundaries; each `unsafe` block is
  justified by a comment.
- Error handling returns typed errors; avoid panics in the payload path.
- Comments explain *why*, not *what*. Doc comments on public items.
- Formatting: `cargo fmt --all`; lints enforced by `cargo clippy`.

## Documentation

All docs under `docs/` and the root `README.md` are bilingual: an
English section followed by an Arabic section inside
`<div dir="rtl" lang="ar">`. `scripts/check-docs.sh` enforces:

- both language sections present;
- no emoji, decorative symbols, or the section-sign character;
- no plan identifiers or AI-tool names;
- no broken internal links;
- every doc linked from `README.md`.

Run it before submitting: `scripts/check-docs.sh`.

## Hardware facts

Any concrete hardware claim (address, register, partition layout, device
capability) must be verifiable. If it cannot be verified, tag it
`UNVERIFIED` and record the verification steps in
[docs/08-hardware-bring-up.md](docs/08-hardware-bring-up.md). Do not
invent hardware facts.

## Pull requests

- Keep changes focused; one logical change per PR.
- Do not change firmware logic, tests, or security policy as a
  documentation-only drive-by.
- Sign commits with your real identity.
- Ensure `cargo test --workspace`, `scripts/accept.sh`, and
  `scripts/check-docs.sh` all pass before requesting review.

## License

By contributing you agree that your contribution is licensed under
Apache-2.0 (see [docs/11-licensing.md](docs/11-licensing.md)). The
project name and logo remain governed by `TRADEMARK.md`.

---

<div dir="rtl" lang="ar">

<a id="ar"></a>

## العربية

المساهمات في GhostLoom مرحّب بها. تصف هذه الوثيقة كيفية إعداد
المستودع والاصطلاحات التي يتبعها الكود وشكل التغيير القابل للمراجعة.

### الإعداد

المتطلبات: أداة Rust حديثة مستقرة (راجع
[`rust-toolchain.toml`](rust-toolchain.toml)) وأهداف `aarch64`/`riscv64`
لبناء الـ firmware. أدوات المضيف تُبنى للهدف المضيف.

```
cargo build --workspace
cargo test --workspace
```

لتشغيل QEMU راجع [docs/03-building.md](docs/03-building.md)؛ ولسير عمل
التطوير راجع [docs/04-development.md](docs/04-development.md).

### اصطلاحات الكود

- `no_std` في الـ crates الأساسية؛ وصول العتاد فقط عبر سمات `gl-hal`.
  كود اللوحة الخاص يعيش في `boards/`.
- لا `unsafe` خارج حدود محددة؛ كل كتلة `unsafe` مبررة بتعليق.
- معالجة الأخطاء تعيد أخطاء مصرّحة؛ تجنّب panics في مسار الحمولة.
- التعليقات تشرح *لماذا* لا *ماذا*. تعليقات توثيقية على العناصر العامة.
- التنسيق: `cargo fmt --all`؛ والفحوصات يفرضها `cargo clippy`.

### الوثائق

كل الوثائق تحت `docs/` و`README.md` في الجذر ثنائية اللغة: قسم إنجليزي
يتبعه قسم عربي داخل `<div dir="rtl" lang="ar">`. يفرض
`scripts/check-docs.sh`:

- وجود قسمي اللغتين؛
- لا إيموجي ولا رموز زخرفية ولا رمز علامة القسم؛
- لا معرّفات خطط ولا أسماء أدوات ذكاء اصطناعي؛
- لا روابط داخلية مكسورة؛
- كل وثيقة مربوطة من `README.md`.

شغّله قبل التقديم: `scripts/check-docs.sh`.

### حقائق العتاد

أي ادعاء عتاد ملموس (عنوان أو سجل أو تخطيط قسم أو قدرة جهاز) يجب أن
يكون قابلًا للتحقق. إذا تعذر التحقق، وسّمه `UNVERIFIED` وسجّل خطوات
التحقق في [docs/08-hardware-bring-up.md](docs/08-hardware-bring-up.md).
لا تخترع حقائق عتاد.

### طلبات الدمج

- أبقِ التغييرات مركزة؛ تغيير منطقي واحد لكل طلب.
- لا تغيّر منطق الـ firmware أو الاختبارات أو سياسة الأمان كمرور
  جانبي في مهمة توثيق.
- وقّع الالتزامات بهويتك الحقيقية.
- تأكد أن `cargo test --workspace` و`scripts/accept.sh` و
  `scripts/check-docs.sh` كلها تنجح قبل طلب المراجعة.

### الترخيص

بالمساهمة توافق على أن مساهمتك مرخّصة بموجب Apache-2.0 (راجع
[docs/11-licensing.md](docs/11-licensing.md)). يبقى اسم المشروع وشعاره
تحت حكم `TRADEMARK.md`.

</div>
