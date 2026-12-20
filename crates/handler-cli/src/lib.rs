pub mod assets;
pub mod bench;
pub mod bench_worker;
pub mod doctor;
pub mod exec;
pub mod orchestration_cmd;
pub mod report;
pub mod solo;
pub mod tui;

pub use assets::{
    desktop_control_base_url, fetch_all_workspaces, focus_desktop_session, is_desktop_running,
    launch_via_desktop, open_unified_runtime, resolve_all_assets, resolve_asset_dir,
    resolve_config_path, DesktopWorkspaceItem, ResolvedAssets,
};
pub use bench::{run_bench, BenchArgs, BenchMetricRow, BenchReport};
pub use bench_worker::{
    apply_tsecbench_env_overrides, run_bench_worker, BenchWorkerArgs, TSecBenchEnvConfig,
};
pub use doctor::{run_doctor, DoctorArgs, DoctorCheckRow, DoctorReport};
pub use exec::{run_exec, ExecArgs};
pub use report::{generate_writeup_markdown, write_all_reports, ReportArtifacts};
pub use solo::{OperatorAction, SoloEngine, SoloRunOptions, SoloRunReport};
pub use tui::{run_tui, TuiOptions};
