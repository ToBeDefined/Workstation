mod gitops;
mod mobile;
mod system;
mod task_gate;
mod workflow;

#[cfg(test)]
mod tests;

pub use gitops::GitOpsAppService;
pub use mobile::MobileVerifyAppService;
pub use system::SystemOpsAppService;
pub use task_gate::TaskGateAppService;
pub use workflow::WorkflowAppService;

pub(super) fn autonomy_rank(profile: &str) -> u8 {
    match profile {
        "A0" => 0,
        "A1" => 1,
        "A2" => 2,
        "A3" => 3,
        _ => 2,
    }
}
