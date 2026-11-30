//! `gl explain <code>` (F-082, docs/11 §6): human explanations for lint
//! rules, GL-Link error codes, and crate error variants — developers should
//! never guess what a failure means.

/// (code, explanation) entries grouped by category.
pub fn lookup(code: &str) -> Option<&'static str> {
    let text = match code {
        // ---- profile lint rules (docs/07 §5, §9) ----
        "L-001" => {
            "الـ schema صالح وprofile_version مدعوم. حدث التركيب عبر gl profile-lint، ورقّم profile_version عند كسر التوافق فقط (07 §7)."
        }
        "L-002" => {
            "risk_map.forbidden مطلوب وغير فارغ — أو اكتب forbidden_none_reason بسبب موثق (مثل لوحات QEMU بلا efuse/rpmb)."
        }
        "L-003" => {
            "لا نطاق T3 في hw_touch_allowlist أبدًا: PLL/ساعات/PMIC/جهد لا تُلمس (INV-3). النوع T3 غير موجود في النظام."
        }
        "L-004" => "كل قسم داخلي protected: true إلا بتعليل — حماية التخزين الافتراضية (INV-1).",
        "L-005" => "النضج tested أو أعلى يتطلب [G0, G1] على الأقل في guard.levels (06 §4).",
        "L-006" => {
            "ghost.warm_reboot_survive يتطلب capabilities.dram_retention=true — لا تُفترض النجاة من إعادة الضبط أبدًا (05 §4)."
        }
        "L-007" => {
            "G2 يتطلب capabilities.wp_temporary وحماية كتابة مؤقتة فقط؛ الدائمة/power-on محظورة بلا استثناء (INV-4)."
        }
        "L-008" => "G3 يتطلب el2_available وmmio_ranges — حارس EL2 يحتاج نطاقات معلنة (06 §4).",
        "L-009" => {
            "عناوين الصور (kernel/dtb/initrd/load_addr) داخل RAM، بلا تداخل فيما بينها ولا مع الـ payload أو منطقة Ghost."
        }
        "L-010" => "dtb_in_x0 إلزامي — اتفاقية الدخول الخاصة بكل منصة (04 §2).",
        "L-011" => "ram_budget فوق 50% يولد تحذيرًا — طبقة كبيرة تأكل من ذاكرة الكيرنال.",
        "L-012" => {
            "console.primary يجب أن يكون عنوانه ضمن hw_touch_allowlist — لا وصول خارج القائمة (06 §3)."
        }
        "L-013" => {
            "قيم UNVERIFIED تحذير دائم وتمنع ترقية النضج إلى tested+ — العتاد غير المؤكد لا يتحول لحقائق بصمت (INV-9)."
        }
        "L-014" => "ملف الهاتف يصرح display وinput.keys أو headless: true (07 §9).",
        "L-015" => {
            "display.flush: register يتطلب مدخل T2 في allowlist — تحديث لوحة الأمرية لمس مخصص (06 §12)."
        }
        "L-016" => "مفاتيح الإدخال قراءة فقط — لا يوجد حقل كتابة في النوع أصلًا (06 §12).",
        "L-017" => {
            "install.forbidden_partitions غير فارغة وتتضمن القائمة الافتراضية: xbl, abl, aboot, lk, preloader, modem, persist, efs (06 §11)."
        }
        "L-018" => {
            "install.allowed_partitions ⊆ {boot, init_boot, recovery} — أقسام الإقلاع فقط (INV-12)، وvbmeta أعلام فقط بخطوة منفصلة."
        }
        "L-019" => "boot_key.timeout_ms بين 0 و10000، والمفتاح معرف في input.keys (07 §9).",
        "L-020" => "ui.default_language مدعومة (ar/en) وrtl متسق مع اتجاه اللغة (19 §6).",
        // ---- GL-Link error codes (docs/10 §8) ----
        "EPROTO" => {
            "إطار GL-Link غير صالح (حقل/طول). أعد المصافحة HELLO وتحقق من إصدار البروتوكول."
        }
        "ECRC" => "CRC32C على الإطار لا يطابق — ضجيج على الوسيلة؛ سيعاد الإرسال بآلية §4.",
        "ENOTSUP" => "رسالة/إعداد غير مدعوم على control — تحقق من التوافق (§7).",
        "EBUSY" => "جلسة قائمة بالفعل — أغلقها بSESSION_CLOSE أولًا.",
        "ENOSPC" => "لا مساحة للصورة على الجهاز (ghost on_full=enospc أو حجم القسم).",
        "EPROFILE" => "Profile مرفوض — شغّل gl profile-lint لرؤية القواعد المخترقة.",
        "EGUARD" => "تعذّر تفعيل حارس مطلوب — ABORT لا تخفيض صامت (04 §7).",
        "EVERIFY" => {
            "نتيجة Verify TAMPERED — الكيرنال كتب على تخزين محمي؛ افحص G1/G2 والallowlist."
        }
        "ETIMEOUT" => "مهلة انتهت بلا استجابة (ACK خلال 200ms مع backoff).",
        // ---- gl-ghost errors (crate error.rs) ----
        "GHOST-FULL" => {
            "امتلاء الطبقة وon_full أوقف الكتابة — الجلسة تنتقل FULL وترصد النتيجة (05 §8)."
        }
        "GHOST-POLICY" => {
            "سياسة on_full المطلوبة (compress/spill-remote) غير مبنية في هذه الصورة — النواة fail-safe."
        }
        "GHOST-BACKING" => "فشل I/O من الجهاز — يُعاد للـ Guest ولا يوجد مسار كتابة بديل (05 §5).",
        "GHOST-CHECKPOINT" => "معرف checkpoint/branch غير موجود — ارجع لآخر معرف صحيح من stats.",
        // ---- block errors ----
        "BLK-BADLBA" => "نطاق LBA خارج الجهاز — تحقق من num_blocks وحجم الطلب.",
        "BLK-BADBUFFER" => "الـ buffer ليس من مضاعفات حجم الكتلة (05 §10).",
        _ => return None,
    };
    Some(text)
}

/// (code-range, description) rows of the category listing shown when
/// `gl explain` runs without a code (docs/11 §6); the caller paints them.
pub const CATEGORY_ROWS: &[(&str, &str)] = &[
    ("L-001…L-020", "قواعد profile-lint (docs/07 §5, §9)"),
    ("EPROTO…ETIMEOUT", "أكواد أخطاء GL-Link (docs/10 §8)"),
    ("GHOST-*", "أخطاء Ghost Layer"),
    ("BLK-*", "أخطاء أجهزة الكتل"),
];
