use clap::Subcommand;

#[derive(Debug, Subcommand)]
pub(crate) enum RepoSubcommand {
    /// Show repository diff for a task or directory
    Diff {
        /// Task ID
        #[arg(long)]
        task: Option<String>,

        /// Working directory
        #[arg(long)]
        cwd: Option<String>,
    },

    /// Stage a file path in a repository
    Stage {
        /// Task ID
        #[arg(long)]
        task: Option<String>,

        /// Working directory
        #[arg(long)]
        cwd: Option<String>,

        /// File path to stage
        #[arg(long)]
        path: Option<String>,

        /// Positional file path to stage
        path_arg: Option<String>,
    },

    /// Unstage a file path in a repository
    Unstage {
        /// Task ID
        #[arg(long)]
        task: Option<String>,

        /// Working directory
        #[arg(long)]
        cwd: Option<String>,

        /// File path to unstage
        #[arg(long)]
        path: Option<String>,

        /// Positional file path to unstage
        path_arg: Option<String>,
    },

    /// Discard working tree changes for a file path
    Discard {
        /// Task ID
        #[arg(long)]
        task: Option<String>,

        /// Working directory
        #[arg(long)]
        cwd: Option<String>,

        /// File path to discard
        #[arg(long)]
        path: Option<String>,

        /// Positional file path to discard
        path_arg: Option<String>,
    },

    /// Commit staged (or selected) changes in a repository
    Commit {
        /// Task ID
        #[arg(long)]
        task: Option<String>,

        /// Working directory
        #[arg(long)]
        cwd: Option<String>,

        /// Commit message
        #[arg(short = 'm', long)]
        message: String,

        /// Optional branch name to create or commit onto
        #[arg(long)]
        branch: Option<String>,

        /// Specific file paths to stage and commit (repeatable)
        #[arg(long = "path")]
        paths: Vec<String>,

        /// Stage all modified/untracked files before committing
        #[arg(long = "all", alias = "stage-all")]
        stage_all: bool,
    },

    /// Push commits to a remote repository
    Push {
        /// Task ID
        #[arg(long)]
        task: Option<String>,

        /// Working directory
        #[arg(long)]
        cwd: Option<String>,

        /// Remote name (defaults to origin)
        #[arg(long)]
        remote: Option<String>,

        /// Branch name to push
        #[arg(long)]
        branch: Option<String>,

        /// Force push
        #[arg(long)]
        force: bool,

        /// Force push with lease
        #[arg(long)]
        force_with_lease: bool,
    },

    /// Create a GitHub draft pull request
    DraftPr {
        /// Task ID
        #[arg(long)]
        task: Option<String>,

        /// Working directory
        #[arg(long)]
        cwd: Option<String>,

        /// Source branch name
        #[arg(long, alias = "source")]
        source_branch: String,

        /// Target base branch name
        #[arg(long, alias = "target")]
        target_branch: Option<String>,

        /// Pull request title
        #[arg(long)]
        title: String,

        /// Pull request description body
        #[arg(long)]
        body: Option<String>,
    },
}
