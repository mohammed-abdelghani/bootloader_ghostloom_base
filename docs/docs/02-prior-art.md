# 02 — الأعمال السابقة ولماذا «من الصفر»

> نتائج بحث أولي (نوفمبر 2026). ما وُسم بـ `من المعرفة` لم يُتحقق منه بالبحث ويحتاج مراجعة قبل الاعتماد عليه.

## 1. ما هو موجود

| الأداة | ما تفعله | ما ينقصها بالنسبة لـ GhostLoom |
|---|---|---|
| **fastboot boot** (أندرويد وU-Boot) | إقلاع كيرنال/صورة مؤقتًا من الذاكرة بلا فلاش دائم. [U-Boot fastboot](https://docs.u-boot-project.org/en/latest/android/fastboot.html) | لا حماية للتخزين بعد أن يقلع الكيرنال؛ لا يعمل على كل الأجهزة؛ لا تشخيص |
| **U-Boot** (TFTP/USB/CDC ACM/netconsole) | إقلاع من الشبكة والذاكرة، وكونسول USB CDC ACM وnetconsole ([patch CDC ACM](https://lore.kernel.org/all/1637860575-19237-1-git-send-email-loic.poulain@linaro.org/T/)) | لا طبقة حماية كتابة؛ نقل لوحة جديدة = بورت كامل؛ لا نموذج Profile |
| **Android DSU** | تجربة نظام (GSI) في قسم ديناميكي جديد دون المساس بالأصلي. [DSU](https://source.android.com/devices/tech/ota/dynamic-system-updates) | أندرويد فقط، يحتاج bootloader مفتوحًا وTreble، ويكتب أقسامًا جديدة |
| **Live/OverlayFS** (Debian Live، OpenWrt، initfs في OpenBMC) | تغييرات في الذاكرة على مستوى نظام التشغيل. [OpenWrt filesystems](https://openwrt.org/docs/techref/filesystems) | الحماية على مستوى النظام فقط؛ الكيرنال المجرَّب نفسه يستطيع الكتابة على التخزين مباشرة |
| **LAVA (Linaro)** | أتمتة تجارب الكيرنال على لوحات حقيقية | منصة مختبر وليست bootloader؛ مكمّل محتمل لـ GhostLoom |
| **Tow-Boot، barebox، coreboot، rpiboot** | مشاريع firmware/bootloader أو أدوات إقلاع | من المعرفة: لا تجمع الحماية بالذاكرة مع Profile وأدوات تشخيص |

## 2. ما وجدناه ولم نجده

وجدنا كل جزء منفردًا: الإقلاع من الذاكرة، وOverlay على مستوى النظام، وكونسول USB/شبكة، وأتمتة التجارب. **لم نجد في بحثنا الأولي مشروعًا يجمع** حماية كتابة على مستوى الـ bootloader بمستويات متعددة، مع Device Profile تصريحي لتسهيل التخصيص، وبديل UART متكامل، ومنهجية «لا تلمس العتاد المشترك». البحث كان محدودًا؛ يجب مسح أعمق قبل ادعاء الجِدّة (مهمة P0-12).

## 3. لماذا «من الصفر» وليس فرعًا من U-Boot

القرار في `adr/ADR-0001`. ملخصه:

| الاعتبار | فرع من U-Boot | من الصفر |
|---|---|---|
| تحكم في فلسفة التصميم (Profile، Ghost Layer، Guards) | محدود بهيكل ضخم قديم | كامل |
| الترخيص | GPL-2.0 | حر الاختيار (Apache-2.0 OR MIT) |
| سلامة الذاكرة | C | Rust |
| جهد الـ drivers | جاهزة لعشرات الأجهزة | **يجب كتابتها**، وهذا أكبر ثمن |
| سرعة الوصول لجهاز حقيقي | سريعة | أبطأ، لكن مخففة بمبدأ «ورّث ولا تُهيّئ» (لا تدريب DRAM ولا PLL) |
| قابلية الاختبار على المضيف | صعبة | مصممة لها من اليوم الأول |

**كيف نخفف ثمن «من الصفر»:**

1. مبدأ ورّث ولا تُهيّئ يلغي أصعب أجزاء الـ bootloader (تهيئة DRAM والـ PLL والجهد).
2. نطاق الـ drivers صغير عمدًا: كونسول، قراءة تخزين، USB/شبكة اختياريان.
3. استخدام مكتبات Rust مرخّصة بحرية بعد تقييمها (انظر `13-repo-layout.md` قسم الاعتماديات).
4. القراءة من الوثائق الرسمية للعتاد (وليس نسخ كود GPL)، وهذا سبب سياسة clean-room.

## 4. ما نستفيده دون نسخ

- أفكار: بروتوكول fastboot (التحميل المؤقت)، netconsole، الـ overlay في initfs، فصل الأقسام في DSU.
- وثائق: بروتوكول إقلاع Linux لـ ARM64 (من مستندات الكيرنال العامة)، مواصفات eMMC/SD/SDHCI من الجهات الرسمية.
- أدوات: LAVA كنظام مختبر يستهلك `gl ci`.

## 5. مراجع تحتاج تحققًا لاحقًا

مواصفة JEDEC eMMC (أنواع Write-Protect)، وثائق Linux لـ ARM64 booting، مواصفات SDHCI، وثائق الهاتفين المرجعيين (DTB، الشاشة، المفاتيح، الإقلاع).

## 6. أعمال سابقة للحقن والتثبيت (من المعرفة، تحتاج تحققًا)

| العمل | الفكرة | الفرق عن GhostLoom |
|---|---|---|
| أدوات root المبنية على تعديل صورة boot (مثل Magisk) | تعديل صورة الإقلاع محليًا وتثبيتها، مع التعامل مع خانات A/B وAVB | تعدّل ما بعد الكيرنال (ramdisk) ولا تعترض الإقلاع قبل الكيرنال؛ GhostLoom يضع مرحلة قبل الكيرنال (stub) |
| بيئات recovery المخصصة | نظام مصغّر يُدخل بمفاتيح الجهاز | لا طبقة حماية كتابة ولا Profile ولا أدوات تشخيص إقلاع |
| `fastboot boot` | تشغيل صورة مؤقتًا بلا تثبيت | أساس نمط T عندنا (`18`) |
| منظومات إقلاع بقوائم (BIOS/UEFI) | مفتاح أثناء الإقلاع لدخول قائمة | مصدر فكرة نافذة المفتاح؛ ننفذها داخل صورة أندرويد |

الدروس: التثبيت على الخانة غير النشطة، الاحتفاظ بالأصل، التعامل الصريح مع AVB، وكون الصور تُنتج محليًا ولا تُوزَّع.

## 7. الفحص الأعمق (P0-12، نوفمبر 2026 — بحث ويب فعلي)

مسح أعمق يؤكد خلاصة القسم 2: **لم نجد مشروعًا يجمع** الحماية على مستوى الـ bootloader مع طبقة COW في الذاكرة وProfile تصريحي وبديل UART. أقرب المشاريع المكتشفة:

| العمل | ما هو | المصدر | الفرق عن GhostLoom |
|---|---|---|---|
| **Android GBL (Generic Boot Loader)** | bootloader قياسي من Google كتطبيق **UEFI** يعمل فوق EDK2/U-Boot، يوحّد إقلاع أندرويد ويحمّل الكيرنال/DTB/ramdisk عبر بروتوكولات EFI؛ المصدر في AOSP (`platform/bootable/libbootloader`)، ومذكور في Android 16 | [GBL Overview](https://source.android.com/docs/core/architecture/bootloader/generic-bootloader)، [LPC 2024](https://lpc.events/event/18/contributions/1704/attachments/1550/3231/Android%20Generic%20Boot%20Loader.pdf)، [AOSP libbootloader](https://android.googlesource.com/platform/bootable/libbootloader/) | يوحّد التحميل لا الحماية: لا Ghost Layer ولا Guards ولا Profile تصريحي للتخصيص ولا بديل UART؛ يشترط firmware UEFI فوقه (هو نفسه مرحلة قبل أخيرة). **الأقرب لنا جديدًا** — يُراقب ويعرض على المضيف عبر fastboot بدلنا في نمط T مستقبلًا؟ (سؤال للمرحلة 1) |
| **kexecboot** | «linux-as-bootloader»: كيرنال Linux مصغر + initramfs بقائمة framebuffer تستخدم `kexec` للانتقال للكيرنال الهدف؛ يعمل من RAM ويُبقي الوسائط read-only | [وصفة OpenEmbedded](https://git.openembedded.org/meta-openembedded/tree/meta-initramfs/recipes-bsp/kexecboot/kexecboot.inc) | يحتاج كيرنل Linux كاملًا كمرحلة إقلاع (حجم وتعقيد)، وkexec من Linux إلى Linux فقط؛ لا طبقة كتابة COW على مستوى الـ bootloader ولا Guards ولا Profile |
| **MultiROM + kexec-hardboot + [dtbootmenu](https://github.com/zagto/dtbootmenu)** | تعدد إقلاعات على أندرويد القديم (قبل Treble): patch في الكيرنال الأساسي يسمح بـ kexec لكيرنل ثانٍ محفوظ في RAM مع إعادة تشغيل عتادية | [XDA kexec-hardboot](https://xdaforums.com/t/kexec-hardboot-patch.2104706) | يعمل **بعد** الكيرنل (داخل كيرنل مرقّع) لا قبله؛ يتطلب كيرنل أساسي مرقّع وTWRP؛ لا حماية كتابة ولا تشخيص؛ راكد اليوم |
| **أبحاث أمان الـ bootloaders** (Untethered initroot، fastboot oem vuln — USENIX WOOT '17) | هجمات حقن cmdline عبر ثغرات ABOOT — قراءة دفاعية لنموذج التهديد | [alephsecurity](https://alephsecurity.com/2017/08/30/untethered-initroot)، [USENIX WOOT'17](https://www.usenix.org/system/files/conference/woot17/woot17-paper-hay.pdf) | ليست أدوات منافسة؛ تُغذي قائمة الأسطح الأمنية في `06` (فحص cmdline، حدود المحللات) |

**خلاصة الجِدّة بعد الفحص الأعمق:** تركيبة GhostLoom (COW في الذاكرة على مستوى الـ bootloader + مستويات حماية + Profile تصريحي + بديل UART + fail-open) ما زالت بلا مقابل معروف. أقرب تطور خارجي هو GBL — نختلف عنه في الهدف (الحماية والتجريب مقابل توحيد الإقلاع) وفي البنية (مستقل بلا UEFI firmware، Rust clean-room).

## 8. فحص الاسم (O-14 — المسح الأولي، نوفمبر 2026)

بحث بالاسم الدقيق «GhostLoom» وجد نتائجتين فقط، في نطاقين مختلفين كليًا:

1. **Ghostloom Leggings** — عنصر مُدرّع في لعبة World of Warcraft (Classic/WotLK) — [Wowhead](https://www.wowhead.com/classic/item=14545/ghostloom-leggings). نطاق ألعاب، لا صلة بالبرمجيات.
2. **[tonylea/ghostloom](https://github.com/tonylea/ghostloom)** — مشروع صغير لإدارة حملات ألعاب الطاولة لـ GMs، مرخّص MIT — برمجيات لكن مجال مختلف تمامًا (أدوات RPG مقابل bootloader firmware).

**التقييم:** لا تعارض في مجال firmware/أدوات المطورين؛ احتمال الالتباس منخفض. وقيود الغرض في `15` §3 تحمي الموقف أيضًا. عند أي توسع علني: التمييز بـ «GhostLoom Bootloader (GLB)» في التوثيق العلني.

**المسح الحي (2026-12-02 — O-14 أُغلقت بقرار المالك):** استعلامات مباشرة على الويب وGitHub API وcrates.io والنطاقات لم تجد علامة أو منتج برمجي بالاسم «GhostLoom»؛ إضافات على النتائج أعلاه: مجموعة NFT «GhostLoom» على Berachain (crypto collectibles)، ومستودعا GitHub «GHOSTLOOM» (رؤية حاسوبية) و«ghostloom-rpg» — كلها خارج المجال. النطاقات `ghostloom.com/.dev/.org/.net` بلا سجلات DNS. التفاصيل في `15` §7.4؛ استعلام محامٍ علامات للفئات 9/42 يبقى توصية اختيارية قبل أي تسجيل رسمي.
