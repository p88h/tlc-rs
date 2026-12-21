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
        let ops = self.with_scratch_scope(|cx| {
            let base = cx.b.scratch(cx.layout.slots());
            let var_count = cx.vars.len();
            let saved = (
                cx.assigned,
                std::mem::take(&mut cx.flags),
                cx.in_action,
                cx.mult,
                cx.suppress_soft,
                std::mem::replace(&mut cx.var_flags, vec![None; var_count]),
                cx.active_var,
            );
            cx.sink = Some((found, base));
            cx.assigned = 0;
            cx.in_action = true;
            cx.mult = None;
            cx.suppress_soft = false;
            cx.active_var = None;
            let work = vec![Pend {
                node: arg,
                env: env.clone(),
            }];
            cx.loop_depth += 1;
            let outcome = cx.capture_path(|cx| cx.run(work));
            cx.loop_depth -= 1;
            cx.sink = None;
            cx.assigned = saved.0;
            cx.flags = saved.1;
            cx.in_action = saved.2;
            cx.mult = saved.3;
            cx.suppress_soft = saved.4;
            cx.var_flags = saved.5;
            cx.active_var = saved.6;
            let (ops, ()) = outcome?;
            Ok(ops)
        })?;
        self.b.push(Op::Branch { body: ops });
        Ok(found)
    }
}
