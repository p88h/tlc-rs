use super::{RandomGuard, RandomState, Slot, StateId, RANDOM};

#[derive(Clone)]
pub struct RandomContext(RandomState);

impl RandomContext {
    pub fn worker_for(state: Option<(StateId, u64, u32)>) -> RandomContext {
        let mut context = RANDOM.with(|random| random.borrow().clone());
        context.in_worker = true;
        context.worker = Slot::new();
        context.worker.current =
            state.map(|(state_id, fingerprint, level)| (state_id, fingerprint as i64, level));
        RandomContext(context)
    }

    pub fn drew(&self) -> bool {
        self.0.worker.rng.is_some()
    }

    pub fn run<R>(&mut self, run: impl FnOnce() -> R) -> R {
        let installed = std::mem::replace(&mut self.0, RandomState::empty());
        let caller = RANDOM.with(|random| std::mem::replace(&mut *random.borrow_mut(), installed));
        let _guard = RandomGuard(caller);
        let result = run();
        self.0 = RANDOM.with(|random| random.borrow().clone());
        result
    }
}

impl RandomState {
    fn empty() -> RandomState {
        RandomState {
            seed: 0,
            main: Slot::new(),
            worker: Slot::new(),
            in_worker: false,
        }
    }
}
