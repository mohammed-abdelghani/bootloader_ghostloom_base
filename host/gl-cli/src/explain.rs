//! `gl explain <code>` (docs/07-gl-link-and-host-tools.md): human explanations for lint
//! rules, GL-Link error codes, and crate error variants — developers should
//! never guess what a failure means.

/// (code, explanation) entries grouped by category.
pub fn lookup(code: &str) -> Option<&'static str> {
    let text = match code {
        // ---- profile lint rules (docs/06-device-profile-reference.md) ----
        "L-001" => {
            "الـ schema صالح وprofile_version مدعوم. حدث التركيب عبر gl profile-lint، ورقّم profile_version عند كسر التوافق فقط (docs/06-device-profile-reference.md)."
        }
        "L-002" => {
            "risk_map.forbidden مطلوب وغير فارغ — أو اكتب forbidden_none_reason بسبب موثق (مثل لوحات QEMU بلا efuse/rpmb)."
        }
        "L-003" => {
            "لا نطاق T3 في hw_touch_allowlist أبدًا: PLL/ساعات/PMIC/جهد لا تُلمس. النوع T3 غير موجود في النظام."
        }
        "L-004" => "كل قسم داخلي protected: true إلا بتعليل — حماية التخزين الافتراضية.",
        "L-005" => {
            "النضج tested أو أعلى يتطلب [G0, G1] على الأقل في guard.levels (docs/09-security-model.md)."
        }
        "L-006" => {
            "ghost.warm_reboot_survive يتطلب capabilities.dram_retention=true — لا تُفترض النجاة من إعادة الضبط أبدًا (docs/01-architecture.md)."
        }
        "L-007" => {
            "G2 يتطلب capabilities.wp_temporary وحماية كتابة مؤقتة فقط؛ الدائمة/power-on محظورة بلا استثناء."
        }
        "L-008" => {
            "G3 يتطلب el2_available وmmio_ranges — حارس EL2 يحتاج نطاقات معلنة (docs/09-security-model.md)."
        }
        "L-009" => {
            "عناوين الصور (kernel/dtb/initrd/load_addr) داخل RAM، بلا تداخل فيما بينها ولا مع الـ payload أو منطقة Ghost."
        }
        "L-010" => "dtb_in_x0 إلزامي — اتفاقية الدخول الخاصة بكل منصة (docs/01-architecture.md).",
        "L-011" => "ram_budget فوق 50% يولد تحذيرًا — طبقة كبيرة تأكل من ذاكرة الكيرنال.",
        "L-012" => {
            "console.primary يجب أن يكون عنوانه ضمن hw_touch_allowlist — لا وصول خارج القائمة (docs/09-security-model.md)."
        }
        "L-013" => {
            "قيم UNVERIFIED تحذير دائم وتمنع ترقية النضج إلى tested+ — العتاد غير المؤكد لا يتحول لحقائق بصمت."
        }
        "L-014" => {
            "ملف الهاتف يصرح display وinput.keys أو headless: true (docs/06-device-profile-reference.md)."
        }
        "L-015" => {
            "display.flush: register يتطلب مدخل T2 في allowlist — تحديث لوحة الأمرية لمس مخصص (docs/09-security-model.md)."
        }
        "L-016" => {
            "مفاتيح الإدخال قراءة فقط — لا يوجد حقل كتابة في النوع أصلًا (docs/09-security-model.md)."
        }
        "L-017" => {
            "install.forbidden_partitions غير فارغة وتتضمن القائمة الافتراضية: xbl, abl, aboot, lk, preloader, modem, persist, efs (docs/09-security-model.md)."
        }
        "L-018" => {
            "install.allowed_partitions ⊆ {boot, init_boot, recovery} — أقسام الإقلاع فقط ، وvbmeta أعلام فقط بخطوة منفصلة."
        }
        "L-019" => {
            "boot_key.timeout_ms بين 0 و10000، والمفتاح معرف في input.keys (docs/06-device-profile-reference.md)."
        }
        "L-020" => {
            "ui.default_language مدعومة (ar/en) وrtl متسق مع اتجاه اللغة (docs/02-components.md)."
        }
        // ---- GL-Link error codes (docs/07-gl-link-and-host-tools.md) ----
        "EPROTO" => {
            "إطار GL-Link غير صالح (حقل/طول). أعد المصافحة HELLO وتحقق من إصدار البروتوكول."
        }
        "ECRC" => "CRC32C على الإطار لا يطابق — ضجيج على الوسيلة؛ سيعاد الإرسال بآلية.",
        "ENOTSUP" => "رسالة/إعداد غير مدعوم على control — تحقق من التوافق.",
        "EBUSY" => "جلسة قائمة بالفعل — أغلقها بSESSION_CLOSE أولًا.",
        "ENOSPC" => "لا مساحة للصورة على الجهاز (ghost on_full=enospc أو حجم القسم).",
        "EPROFILE" => "Profile مرفوض — شغّل gl profile-lint لرؤية القواعد المخترقة.",
        "EGUARD" => "تعذّر تفعيل حارس مطلوب — ABORT لا تخفيض صامت (docs/01-architecture.md).",
        "EVERIFY" => {
            "نتيجة Verify TAMPERED — الكيرنال كتب على تخزين محمي؛ افحص G1/G2 والallowlist."
        }
        "ETIMEOUT" => "مهلة انتهت بلا استجابة (ACK خلال 200ms مع backoff).",
        // ---- gl-ghost errors (crate error.rs) ----
        "GHOST-FULL" => {
            "امتلاء الطبقة وon_full أوقف الكتابة — الجلسة تنتقل FULL وترصد النتيجة (docs/01-architecture.md)."
        }
        "GHOST-POLICY" => {
            "سياسة on_full المطلوبة (compress/spill-remote) غير مبنية في هذه الصورة — النواة fail-safe."
        }
        "GHOST-BACKING" => {
            "فشل I/O من الجهاز — يُعاد للـ Guest ولا يوجد مسار كتابة بديل (docs/01-architecture.md)."
        }
        "GHOST-CHECKPOINT" => "معرف checkpoint/branch غير موجود — ارجع لآخر معرف صحيح من stats.",
        // ---- block errors ----
        "BLK-BADLBA" => "نطاق LBA خارج الجهاز — تحقق من num_blocks وحجم الطلب.",
        "BLK-BADBUFFER" => "الـ buffer ليس من مضاعفات حجم الكتلة (docs/01-architecture.md).",
        _ => return None,
    };
    Some(text)
}

/// (code-range, description) rows of the category listing shown when
/// `gl explain` runs without a code (docs/07-gl-link-and-host-tools.md); the caller paints them.
pub const CATEGORY_ROWS: &[(&str, &str)] = &[
    (
        "L-001…L-020",
        "قواعد profile-lint (docs/06-device-profile-reference.md)",
    ),
    (
        "EPROTO…ETIMEOUT",
        "أكواد أخطاء GL-Link (docs/07-gl-link-and-host-tools.md)",
    ),
    ("GHOST-*", "أخطاء Ghost Layer"),
    ("BLK-*", "أخطاء أجهزة الكتل"),
];
