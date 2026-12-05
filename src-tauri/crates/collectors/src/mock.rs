//! Fake collectors for tests. Never compiled into the app.

use crate::{Collector, SensorCapability, Snapshot, Tier};

pub struct MockCollector {
    pub id: &'static str,
    pub tier: Tier,
    pub values: Vec<f64>,
    pub idx: usize,
    pub background: bool,
    pub on_demand: bool,
}

impl MockCollector {
    pub fn new(id: &'static str, tier: Tier, values: Vec<f64>) -> Self {
        Self { id, tier, values, idx: 0, background: true, on_demand: false }
    }
}

impl Collector for MockCollector {
    fn id(&self) -> &'static str {
        self.id
    }
    fn tier(&self) -> Tier {
        self.tier
    }
    fn capabilities(&mut self) -> Vec<SensorCapability> {
        vec![SensorCapability::new(self.id, self.id, "Mock", mp_core::DataStatus::Live, "mock", None)]
    }
    fn sample(&mut self) -> anyhow::Result<Snapshot> {
        let v = *self.values.get(self.idx).ok_or_else(|| anyhow::anyhow!("mock exhausted"))?;
        self.idx += 1;
        Ok(Snapshot { data: serde_json::json!({ "v": v }), metrics: vec![(format!("{}.v", self.id), v)] })
    }
    fn needed_in_background(&self) -> bool {
        self.background
    }
    fn default_enabled(&self) -> bool {
        !self.on_demand
    }
}

pub struct FailingCollector(pub &'static str);

impl Collector for FailingCollector {
    fn id(&self) -> &'static str {
        self.0
    }
    fn tier(&self) -> Tier {
        Tier::Fast
    }
    fn capabilities(&mut self) -> Vec<SensorCapability> {
        vec![]
    }
    fn sample(&mut self) -> anyhow::Result<Snapshot> {
        anyhow::bail!("simulated source failure")
    }
}

pub struct PanickingCollector(pub &'static str);

impl Collector for PanickingCollector {
    fn id(&self) -> &'static str {
        self.0
    }
    fn tier(&self) -> Tier {
        Tier::Fast
    }
    fn capabilities(&mut self) -> Vec<SensorCapability> {
        panic!("discovery panic")
    }
    fn sample(&mut self) -> anyhow::Result<Snapshot> {
        panic!("sample panic")
    }
}
