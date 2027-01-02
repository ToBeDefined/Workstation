use crate::{Db, SqliteUnitOfWork};
use crate::{
    SqliteAuthRepo, SqliteCheckpointRepo, SqliteEventRepo, SqliteGateRepo, SqliteLeaseRepo,
    SqliteMaintenanceRepo, SqliteMetaRepo, SqlitePolicyRuleRepo, SqliteTaskRepo,
    SqliteTemplateRepo, SqliteWorkflowRepo,
};
use std::sync::Arc;
use workstation_application::{
    AuthRepository, CheckpointRepository, EventBroadcaster, EventRepository, GateRepository,
    LeaseRepository, MaintenanceRepository, MetaRepository, PolicyRuleRepository, TaskRepository,
    TemplateRepository, WorkflowRepository,
};

/// One repository set per database and event bus. Cloned server handles
/// share the same adapters, graph transaction manager and template gateway.
pub struct SqliteRepositories {
    pub uow: Arc<SqliteUnitOfWork>,
    pub tasks: Arc<dyn TaskRepository>,
    pub gates: Arc<dyn GateRepository>,
    pub leases: Arc<dyn LeaseRepository>,
    pub workflows: Arc<dyn WorkflowRepository>,
    pub checkpoints: Arc<dyn CheckpointRepository>,
    pub events: Arc<dyn EventRepository>,
    pub policy_rules: Arc<dyn PolicyRuleRepository>,
    pub templates: Arc<dyn TemplateRepository>,
    pub auth: Arc<dyn AuthRepository>,
    pub meta: Arc<dyn MetaRepository>,
    pub maintenance: Arc<dyn MaintenanceRepository>,
}

impl SqliteRepositories {
    pub fn new(db: Db, broadcaster: Arc<dyn EventBroadcaster>) -> Self {
        let uow = SqliteUnitOfWork::new(db.clone(), broadcaster.clone());
        Self {
            uow: uow.clone(),
            tasks: SqliteTaskRepo::with_uow(uow.clone()),
            gates: SqliteGateRepo::new(db.clone(), broadcaster.clone()),
            leases: SqliteLeaseRepo::new(db.clone()),
            workflows: SqliteWorkflowRepo::new(db.clone(), broadcaster.clone()),
            checkpoints: SqliteCheckpointRepo::new(db.clone(), broadcaster),
            events: SqliteEventRepo::with_uow(uow),
            policy_rules: SqlitePolicyRuleRepo::new(db.clone()),
            templates: SqliteTemplateRepo::new(db.clone()),
            auth: SqliteAuthRepo::new(db.clone()),
            meta: SqliteMetaRepo::new(db.clone()),
            maintenance: SqliteMaintenanceRepo::new(db),
        }
    }
}
