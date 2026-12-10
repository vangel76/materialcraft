use materialcraft_nodes::atomic::BlurExecution;
use std::collections::BTreeMap;

/// Actual device evaluations and transfers within one cook, including nested instances.
#[derive(Clone, Debug, Default)]
pub struct GpuWork {
    pub operations: BTreeMap<String, usize>,
    /// Completed kernel dispatches. One Blur operation can execute several kernels.
    pub dispatches: u64,
    pub input_upload_bytes: u64,
    pub reused_input_bytes: u64,
    pub readback_bytes: u64,
}

impl GpuWork {
    pub(crate) fn record(&mut self, definition: &str, execution: &BlurExecution) {
        *self.operations.entry(definition.to_owned()).or_default() += 1;
        self.record_submission(execution);
    }

    pub(crate) fn record_filters(&mut self, inputs: usize, filters: &[materialcraft_nodes::atomic::GrayFilter], execution: &BlurExecution) {
        // The shared filter plan can skip an unused branch of a Switch
        let mut live = Vec::new();
        if execution.dispatches as usize != filters.len() {
            live.resize(filters.len(), false);
            if let Some(output) = live.last_mut() {
                *output = true;
            }
            for (index, filter) in filters.iter().enumerate().rev() {
                if live[index] {
                    for slot in filter.inputs() {
                        if let Some(source) = slot.checked_sub(inputs).and_then(|index| live.get_mut(index)) {
                            *source = true;
                        }
                    }
                }
            }
        }

        for (index, filter) in filters.iter().enumerate() {
            if live.get(index).copied().unwrap_or(true) {
                *self.operations.entry(filter.definition().into()).or_default() += 1;
            }
        }
        self.record_submission(execution);
    }

    fn record_submission(&mut self, execution: &BlurExecution) {
        self.dispatches = self.dispatches.saturating_add(u64::from(execution.dispatches));
        self.input_upload_bytes = self.input_upload_bytes.saturating_add(execution.input_upload_bytes);
        self.reused_input_bytes = self.reused_input_bytes.saturating_add(execution.reused_input_bytes);
        self.readback_bytes = self.readback_bytes.saturating_add(execution.readback_bytes);
    }
}
