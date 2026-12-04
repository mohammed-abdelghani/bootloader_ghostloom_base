//! Boot-path DTB preparation (docs/01-architecture.md + docs/09-security-model.md): parse the guest DTB,
//! apply Guard G1 `dtb_rules`, apply loader handoff edits, re-serialize.
//!
//! This is the S7-prep nucleus the firmware boot path calls once the session
//! has images/profile/handoff parameters; it is host-testable (AP-5).

use alloc::string::String;
use alloc::vec::Vec;
use gl_fdt::DeviceTree;
use gl_loader::HandoffParams;
use gl_profile::{DtbRules, El, Memory, Profile, RamRegion};

/// Why guest-DTB preparation failed.
#[derive(Debug)]
pub enum BootPrepError {
    /// DTB parse or re-serialize failed.
    Fdt(gl_fdt::FdtError),
    /// Guard G1 `dtb_rules` could not be applied.
    Rules(gl_guard::DtbRulesError),
    /// Loader handoff edits (chosen/initrd/reserved/session) failed.
    Loader(gl_loader::LoaderError),
    /// No profile RAM region contains `image_addrs.kernel`.
    NoRamRegion,
}

impl core::fmt::Display for BootPrepError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Fdt(e) => core::write!(f, "dtb: {e}"),
            Self::Rules(e) => core::write!(f, "dtb rules: {e}"),
            Self::Loader(e) => core::write!(f, "handoff: {e}"),
            Self::NoRamRegion => f.write_str("no RAM region contains image_addrs.kernel"),
        }
    }
}

/// Prepare the guest DTB bytes for handoff: G1 rules first, then the loader's
/// `/chosen`/initrd/reserved-memory/session edits, then serialize.
// spec: docs/01-architecture.md (تعديلات DTB) + docs/09-security-model.md (G1 dtb_rules) + docs/06-device-profile-reference.md
pub fn prepare_guest_dtb(
    dtb: &[u8],
    rules: &DtbRules,
    handoff: &HandoffParams,
) -> Result<Vec<u8>, BootPrepError> {
    let mut tree = DeviceTree::parse(dtb).map_err(BootPrepError::Fdt)?;
    gl_guard::apply_dtb_rules(&mut tree, rules).map_err(BootPrepError::Rules)?;
    gl_loader::prepare_dtb(&mut tree, handoff).map_err(BootPrepError::Loader)?;
    gl_fdt::ser::serialize(&tree).map_err(BootPrepError::Fdt)
}

/// Images + session inputs for one boot (docs/01-architecture.md S5–S7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootRequest {
    pub kernel: Vec<u8>,
    pub dtb: Vec<u8>,
    pub initrd: Vec<u8>,
    pub cmdline: String,
    pub session_id: [u8; 16],
    /// Ghost + Black Box reserved region for `/reserved-memory` (docs/01-architecture.md).
    pub ghost_region: Option<(u64, u64)>,
}

/// Result of S5–S7 prep: validated placement + the DTB bytes to hand off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootPlan {
    pub kernel_addr: u64,
    pub dtb_addr: u64,
    pub initrd_start: u64,
    pub initrd_end: u64,
    pub kernel_len: usize,
    pub initrd_len: usize,
    pub enter_el: El,
    pub cmdline: String,
    pub session_id: [u8; 16],
    pub prepared_dtb: Vec<u8>,
}

fn ram_region(memory: &Memory) -> Result<&RamRegion, BootPrepError> {
    let kernel = memory.image_addrs.kernel;
    memory
        .ram
        .iter()
        .find(|r| kernel >= r.base && kernel < r.base.saturating_add(r.size))
        .ok_or(BootPrepError::NoRamRegion)
}

/// Slice inputs for the firmware boot path: images already sit in RAM at the
/// profile `image_addrs`, so no `Vec` copy of the kernel is needed.
#[derive(Debug, Clone, Copy)]
pub struct BootInputs<'a> {
    pub kernel: &'a [u8],
    pub dtb: &'a [u8],
    pub initrd: &'a [u8],
    pub cmdline: &'a str,
    pub session_id: [u8; 16],
    pub ghost_region: Option<(u64, u64)>,
}

fn prepare_boot_inner(
    memory: &Memory,
    rules: &DtbRules,
    enter_el: El,
    inputs: &BootInputs<'_>,
) -> Result<BootPlan, BootPrepError> {
    let ram = ram_region(memory)?;
    let ia = memory.image_addrs;
    let cmdline = String::from(inputs.cmdline);
    let initrd_end = ia
        .initrd
        .checked_add(inputs.initrd.len() as u64)
        .ok_or(gl_loader::LoaderError::BadValue)
        .map_err(BootPrepError::Loader)?;
    gl_loader::preflight(
        inputs.kernel,
        inputs.dtb,
        ia.kernel,
        ia.dtb,
        ia.initrd,
        initrd_end,
        ram.base,
        ram.size,
    )
    .map_err(BootPrepError::Loader)?;
    let handoff = HandoffParams {
        cmdline: cmdline.clone(),
        initrd_start: ia.initrd,
        initrd_end,
        ghost_region: inputs.ghost_region,
        disable_nodes: Vec::new(),
        session_id: inputs.session_id,
    };
    let prepared_dtb = prepare_guest_dtb(inputs.dtb, rules, &handoff)?;
    gl_loader::check_dtb(
        ia.dtb,
        prepared_dtb.len() as u64,
        ia.kernel,
        inputs.kernel.len() as u64,
        ram.base,
        ram.size,
    )
    .map_err(BootPrepError::Loader)?;
    Ok(BootPlan {
        kernel_addr: ia.kernel,
        dtb_addr: ia.dtb,
        initrd_start: ia.initrd,
        initrd_end,
        kernel_len: inputs.kernel.len(),
        initrd_len: inputs.initrd.len(),
        enter_el,
        cmdline,
        session_id: inputs.session_id,
        prepared_dtb,
    })
}

/// Run S5 preflight + S7 DTB prep against profile `memory`/`dtb_rules`.
// spec: docs/01-architecture.md (S5.preflight_ok → S7.dtb_ready) + docs/06-device-profile-reference.md
pub fn prepare_boot(
    memory: &Memory,
    rules: &DtbRules,
    enter_el: El,
    req: BootRequest,
) -> Result<BootPlan, BootPrepError> {
    let inputs = BootInputs {
        kernel: &req.kernel,
        dtb: &req.dtb,
        initrd: &req.initrd,
        cmdline: &req.cmdline,
        session_id: req.session_id,
        ghost_region: req.ghost_region,
    };
    prepare_boot_inner(memory, rules, enter_el, &inputs)
}

/// Slice-based entry for the firmware boot path (see [`BootInputs`]).
pub fn prepare_boot_ram(
    memory: &Memory,
    rules: &DtbRules,
    enter_el: El,
    inputs: &BootInputs<'_>,
) -> Result<BootPlan, BootPrepError> {
    prepare_boot_inner(memory, rules, enter_el, inputs)
}

/// `prepare_boot` driven straight from a Device Profile (docs/06-device-profile-reference.md handoff).
pub fn prepare_boot_profile(
    profile: &Profile,
    req: BootRequest,
) -> Result<BootPlan, BootPrepError> {
    let enter_el = profile
        .handoff
        .as_ref()
        .and_then(|h| h.el_for_guest)
        .unwrap_or(profile.entry.el);
    prepare_boot(&profile.memory, &profile.guard.dtb_rules, enter_el, req)
}
