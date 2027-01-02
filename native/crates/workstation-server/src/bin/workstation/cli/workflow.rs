use clap::Subcommand;

#[derive(Debug, Subcommand)]
pub(crate) enum WorkflowSubcommand {
    /// Show workflow DAG graph for a task
    Show {
        #[arg(long)]
        task: Option<String>,
        task_id: Option<String>,
    },
    /// Add a node to a task workflow
    Add {
        #[arg(long)]
        task: Option<String>,
        #[arg(long)]
        node: Option<String>,
        #[arg(long)]
        title: Option<String>,
        #[arg(long, default_value = "command")]
        kind: String,
        #[arg(long)]
        goal: Option<String>,
        #[arg(long)]
        command: Option<String>,
        #[arg(long)]
        deps: Option<String>,
        #[arg(long)]
        after: Option<String>,
        #[arg(long)]
        before: Option<String>,
        #[arg(long)]
        ver: Option<i64>,
        #[arg(long)]
        idem: Option<String>,
        #[arg(long)]
        reason: Option<String>,
    },
    /// Remove a node from a task workflow
    Remove {
        #[arg(long)]
        task: Option<String>,
        #[arg(long)]
        node: Option<String>,
        #[arg(long)]
        id: Option<String>,
        #[arg(long, default_value = "bypass")]
        rewire: String,
        #[arg(long)]
        force: bool,
        #[arg(long)]
        ver: Option<i64>,
        #[arg(long)]
        idem: Option<String>,
        #[arg(long)]
        reason: Option<String>,
    },
    /// Retry a workflow node
    Retry {
        #[arg(long)]
        task: Option<String>,
        #[arg(long)]
        node: Option<String>,
        #[arg(long)]
        id: Option<String>,
        #[arg(long)]
        downstream: bool,
        #[arg(long)]
        ver: Option<i64>,
        #[arg(long)]
        idem: Option<String>,
        #[arg(long)]
        reason: Option<String>,
    },
    /// Set max parallel nodes for a workflow
    Parallel {
        #[arg(long)]
        task: Option<String>,
        #[arg(long, default_value_t = 3)]
        max: usize,
        #[arg(long)]
        ver: Option<i64>,
        #[arg(long)]
        idem: Option<String>,
        #[arg(long)]
        reason: Option<String>,
    },
    /// List workflow templates
    Templates {
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        query: Option<String>,
        #[arg(long, default_value_t = 50)]
        limit: i64,
    },
    /// Get a workflow template by ID
    TemplateGet {
        #[arg(long)]
        id: Option<String>,
        #[arg(long)]
        tpl: Option<String>,
        template_id: Option<String>,
    },
    /// Create a workflow template
    TemplateCreate {
        #[arg(long)]
        file: Option<String>,
        #[arg(long)]
        workflow_spec: Option<String>,
        #[arg(long)]
        id: Option<String>,
        #[arg(long)]
        tpl: Option<String>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        note: Option<String>,
    },
    /// Publish a new version of a workflow template
    TemplatePublish {
        #[arg(long)]
        file: Option<String>,
        #[arg(long)]
        workflow_spec: Option<String>,
        #[arg(long)]
        id: Option<String>,
        #[arg(long)]
        tpl: Option<String>,
        #[arg(long)]
        note: Option<String>,
        #[arg(long)]
        ver: Option<i64>,
    },
    /// Apply a workflow spec to a task
    Apply {
        #[arg(long)]
        task: Option<String>,
        #[arg(long)]
        file: Option<String>,
        #[arg(long)]
        workflow_spec: Option<String>,
        #[arg(long)]
        no_start: bool,
        #[arg(long)]
        ver: Option<i64>,
        #[arg(long)]
        reason: Option<String>,
    },
    /// Validate a workflow spec
    Validate {
        #[arg(long)]
        file: Option<String>,
        #[arg(long)]
        workflow_spec: Option<String>,
        #[arg(long)]
        cwd: Option<String>,
        #[arg(long)]
        template: bool,
    },
    /// Show workflow mutation history
    History {
        #[arg(long)]
        task: Option<String>,
        #[arg(long, default_value_t = 30)]
        limit: i64,
    },
    /// Rollback a workflow to a previous graph version
    Rollback {
        #[arg(long)]
        task: Option<String>,
        #[arg(long = "version")]
        target_version: Option<i64>,
        #[arg(long)]
        ver: Option<i64>,
    },
}
