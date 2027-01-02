use clap::{Parser, Subcommand};
use std::path::PathBuf;

mod gate;
mod repo;
mod workflow;

pub(crate) use gate::{GateSubcommand, PoolSubcommand};
pub(crate) use repo::RepoSubcommand;
pub(crate) use workflow::WorkflowSubcommand;

#[derive(Debug, Parser)]
#[command(
    name = "workstation",
    version,
    about = "Workstation CLI client for interacting with workstation-server"
)]
pub(crate) struct Cli {
    /// Path to workstation-server Unix domain socket
    #[arg(long, global = true)]
    pub(crate) socket: Option<PathBuf>,

    /// Emit machine-readable JSON output
    #[arg(long, global = true)]
    pub(crate) json: bool,

    #[command(subcommand)]
    pub(crate) command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Run health and environment diagnostics
    Doctor,

    /// Fetch workspace overview
    Overview {
        /// Maximum number of tasks to return
        #[arg(long, default_value_t = 50)]
        limit: i64,
    },

    /// List tasks
    #[command(visible_alias = "tasks")]
    List {
        /// Filter tasks by status (e.g. running, done, waiting_gate)
        #[arg(long)]
        status: Option<String>,

        /// Maximum number of tasks to return
        #[arg(long, default_value_t = 50)]
        limit: i64,
    },

    /// Get detailed mission state for a task
    #[command(visible_alias = "mission")]
    Get {
        /// Task ID
        #[arg(long)]
        task: Option<String>,

        /// Positional task ID
        task_id: Option<String>,
    },

    /// Launch a new Workstation task
    Launch {
        /// Explicit goal text (overrides positional goal words)
        #[arg(long)]
        goal: Option<String>,

        /// Launch mode (autonomy, workflow, session)
        #[arg(long, default_value = "autonomy")]
        mode: String,

        /// Working directory for the task
        #[arg(long)]
        cwd: Option<String>,

        /// Create task without starting execution immediately
        #[arg(long)]
        no_start: bool,

        /// Verification command (repeatable)
        #[arg(long)]
        verify: Vec<String>,

        /// Autonomy profile (A1, A2, A3)
        #[arg(long, default_value = "A2")]
        autonomy: String,

        /// Workspace isolation mode (auto, in-place, worktree, pool)
        #[arg(long)]
        isolation: Option<String>,

        /// Harness driver kind (e.g. omp-rpc, acp)
        #[arg(long)]
        driver: Option<String>,

        /// Custom ACP driver command
        #[arg(long)]
        driver_command: Option<String>,

        /// Budget cap in USD
        #[arg(long)]
        budget: Option<f64>,

        /// Maximum self-heal attempts
        #[arg(long)]
        max_attempts: Option<i64>,

        /// Protected paths (repeatable or comma-separated)
        #[arg(long)]
        protected: Vec<String>,

        /// Optional task title
        #[arg(long)]
        title: Option<String>,

        /// Workflow spec JSON string or file path
        #[arg(long)]
        workflow_spec: Option<String>,

        /// Workflow template ID
        #[arg(long)]
        tpl: Option<String>,

        /// Workflow template version
        #[arg(long = "version")]
        template_version: Option<i64>,

        /// Positional goal words when --goal is not provided
        goal_parts: Vec<String>,
    },

    /// Inspect or mutate task workflows and templates
    Workflow {
        /// Task ID (when invoking `workflow` directly without subcommand)
        #[arg(long)]
        task: Option<String>,

        #[command(subcommand)]
        sub: Option<WorkflowSubcommand>,
    },

    /// Submit a steer/follow-up prompt to a task
    Steer {
        /// Task ID
        #[arg(long)]
        task: Option<String>,

        /// Prompt text
        #[arg(long, default_value = "")]
        text: String,

        /// Steer delivery mode (auto, steer, interrupt)
        #[arg(long, default_value = "auto")]
        mode: String,
    },

    /// Cancel a running task
    Cancel {
        /// Task ID
        #[arg(long)]
        task: Option<String>,

        /// Positional task ID
        task_id: Option<String>,
    },

    /// Pause a running task
    Pause {
        /// Task ID
        #[arg(long)]
        task: Option<String>,

        /// Positional task ID
        task_id: Option<String>,
    },

    /// Resume a paused task
    Resume {
        /// Task ID
        #[arg(long)]
        task: Option<String>,

        /// Positional task ID
        task_id: Option<String>,
    },

    /// Retry a failed or cancelled task
    Retry {
        /// Task ID
        #[arg(long)]
        task: Option<String>,

        /// Positional task ID
        task_id: Option<String>,
    },

    /// Interrupt the current active turn of a task
    Interrupt {
        /// Task ID
        #[arg(long)]
        task: Option<String>,

        /// Positional task ID
        task_id: Option<String>,
    },

    /// Archive (or restore with --unarchive) a task
    Archive {
        /// Task ID
        #[arg(long)]
        task: Option<String>,

        /// Restore an archived task instead of archiving it
        #[arg(long)]
        unarchive: bool,

        /// Positional task ID
        task_id: Option<String>,
    },

    /// Delete a task permanently
    Delete {
        /// Task ID
        #[arg(long)]
        task: Option<String>,

        /// Positional task ID
        task_id: Option<String>,
    },

    /// Run verification commands for a task
    Verify {
        /// Task ID
        #[arg(long)]
        task: Option<String>,

        /// Positional task ID
        task_id: Option<String>,
    },

    /// Repository and GitOps operations
    Repo {
        #[command(subcommand)]
        sub: RepoSubcommand,
    },

    /// List or resolve approval gates
    #[command(visible_alias = "gates")]
    Gate {
        /// Filter gates by status
        #[arg(long)]
        status: Option<String>,

        #[command(subcommand)]
        sub: Option<GateSubcommand>,
    },

    /// Manage workspace directory pool
    Pool {
        #[command(subcommand)]
        sub: Option<PoolSubcommand>,
    },

    /// List connected mobile devices/simulators
    Devices,

    /// Show repository diff for a task or directory
    Diff {
        /// Task ID
        #[arg(long)]
        task: Option<String>,

        /// Working directory
        #[arg(long)]
        cwd: Option<String>,
    },

    /// Apply a worktree task's local changes back to its base repository checkout
    Apply {
        /// Task ID
        #[arg(long)]
        task: Option<String>,

        /// Positional task ID
        task_id: Option<String>,
    },

    /// Open a task's worktree (or base repo) in an external editor or Finder
    Open {
        /// Task ID
        #[arg(long)]
        task: Option<String>,

        /// Positional task ID
        task_id: Option<String>,

        /// Editor ID (cursor, vscode, zed, xcode, terminal)
        #[arg(long)]
        editor: Option<String>,

        /// Reveal the task directory in Finder instead of launching an editor
        #[arg(long)]
        finder: bool,

        /// Open the base repository checkout (`cwd`) instead of the task worktree (`effectiveCwd`)
        #[arg(long)]
        base: bool,
    },

    /// Print JSON schemas for Workstation RPC types (works offline)
    Schemas,
}
