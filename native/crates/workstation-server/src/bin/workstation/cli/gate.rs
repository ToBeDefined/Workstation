use clap::Subcommand;

#[derive(Debug, Subcommand)]
pub(crate) enum GateSubcommand {
    /// Resolve an open approval gate
    Resolve {
        /// Gate ID
        #[arg(long)]
        id: Option<String>,
        /// Positional gate ID
        gate_id: Option<String>,
        #[arg(long)]
        choice: Option<String>,
        #[arg(long)]
        note: Option<String>,
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        digest: Option<String>,
        #[arg(long)]
        rev: Option<i64>,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum PoolSubcommand {
    /// Import directories into the workspace pool
    Import { paths: Vec<String> },
}
