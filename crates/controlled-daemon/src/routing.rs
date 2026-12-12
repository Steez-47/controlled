#![cfg(target_os = "linux")]

use super::AppState;
use controlled_watcher::{ProcFsScanner, ProcessScanner, RuleSet};
use std::time::Duration;

impl AppState {
    pub(super) fn spawn_routing(&self) {
        let weak = std::sync::Arc::downgrade(&self.inner);
        let mut shutdown = self.shutdown_signal();
        tokio::spawn(async move {
            let mut last = None;
            let mut missed = false;
            loop {
                tokio::select! {
                    _ = shutdown.wait_for(|stop| *stop) => break,
                    _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                }
                let Some(inner) = weak.upgrade() else { break };
                let state = AppState { inner };
                let rules = state.store().routes().to_vec();
                let target = if rules.is_empty() {
                    None
                } else {
                    let snapshot = rules.clone();
                    let scan = tokio::task::spawn_blocking(move || {
                        let processes = ProcFsScanner::default().scan()?;
                        Ok::<_, std::io::Error>(
                            RuleSet::new(snapshot)
                                .best_match(&processes, Some(std::process::id()))
                                .map(|m| m.profile_id),
                        )
                    })
                    .await;
                    let Ok(Ok(target)) = scan else { continue };
                    target
                };

                // Bridge a single missing scan during launcher handoffs.
                if target.is_none() && last.is_some() && !rules.is_empty() && !missed {
                    missed = true;
                    continue;
                }
                missed = false;
                // A manual selection wins until the next game transition.
                if target != last {
                    let mut store = state.store();
                    if store.routes() != rules {
                        continue;
                    }
                    last = target;
                    if let Some(profile) = store.route(last.clone()) {
                        state.engine().set_profile(profile);
                        state.inner.route_tx.send_replace(());
                    }
                }
            }
        });
    }
}
