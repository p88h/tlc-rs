use tla_flat::Op;
use tla_flat::Reg;
use tla_sema::graph::Nid;

use super::action::Pend;
use super::cx::Cx;
use super::value::{Env, Res};

impl Cx<'_> {
    pub fn enabled(&mut self, arg: Nid, env: &Env) -> Res<Reg> {
        if self.sink.is_some() {
            return Err("ENABLED inside ENABLED".to_string());
        }
        let found = self.b.konst(0);
        let base = self.b.scratch(self.layout.slots());
        let saved = (
            self.assigned,
            std::mem::take(&mut self.flags),
            self.in_action,
            self.mult,
        );
        self.sink = Some((found, base));
        self.assigned = 0;
        self.in_action = true;
        self.mult = None;
        let work = vec![Pend {
            node: arg,
            env: env.clone(),
        }];
        let outcome = self.capture_path(|cx| cx.run(work));
        self.sink = None;
        self.assigned = saved.0;
        self.flags = saved.1;
        self.in_action = saved.2;
        self.mult = saved.3;
        let (ops, ()) = outcome?;
        self.b.push(Op::Branch { body: ops });
        Ok(found)
    }
}
