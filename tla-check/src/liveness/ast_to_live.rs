//! Tradução da AST para `LiveExpr`, com os contextos das folhas preservados.
//!
//! Derivado de `tlc2/tool/liveness/Liveness.java (astToLive, astToLiveAppl)`, tag v1.7.4.

use tla_eval::action::Action;
use tla_eval::context::Context;
use tla_eval::obj::Obj;
use tla_eval::opcode::*;
use tla_eval::tool::ToolInner;
use tla_msg::ec;

use tla_sema::graph::{Data, Nid};
use tla_value::error::{fail_params, VResult};
use tla_value::Value;

use super::LiveExpr;

pub fn from_action(tool: &ToolInner, action: &Action) -> VResult<LiveExpr> {
    from_action_with_ext(tool, action, false)
}

pub fn from_action_with_ext(
    tool: &ToolInner,
    action: &Action,
    ext_mode: bool,
) -> VResult<LiveExpr> {
    let con = tool.action_context(action, false);
    ast_to_live(tool, action.pred, &con, ext_mode, true)
}

fn ast_to_live(
    tool: &ToolInner,
    node: Nid,
    con: &Context,
    ext_mode: bool,
    allow_arrow: bool,
) -> VResult<LiveExpr> {
    match &tool.sema.node(node).data {
        Data::OpAppl(_) => ast_to_live_appl(tool, node, con, ext_mode, allow_arrow),
        Data::LetIn(let_in) => ast_to_live(tool, let_in.body, con, ext_mode, allow_arrow),
        Data::SubstIn(subst) | Data::ApSubstIn(subst) => {
            let mut con1 = con.clone();
            for sub in &subst.substs {
                con1.push(sub.op, tool.get_val(sub.expr, &con1, false));
            }
            ast_to_live(tool, subst.body, &con1, ext_mode, allow_arrow)
        }
        _ => leaf_by_level(tool, node, con, tool.get_level_bound(node, con)),
    }
}

fn ast_to_live_appl(
    tool: &ToolInner,
    node: Nid,
    con: &Context,
    ext_mode: bool,
    allow_arrow: bool,
) -> VResult<LiveExpr> {
    let appl = tool.sema.op_appl(node);
    let args = &appl.operands;
    let operator = appl.operator;
    let mut opcode = op_code(&tool.sema.name(operator));
    if opcode == 0 {
        match tool.lookup(operator, con, false) {
            Obj::Node(def) if tool.sema.is_op_def(def) => {
                opcode = op_code(&tool.sema.name(def));
                if opcode == 0 {
                    if let Ok(Some(result)) =
                        expand_user_operator(tool, node, con, def, ext_mode, allow_arrow)
                    {
                        return Ok(result);
                    }
                }
            }
            Obj::Value(Value::Bool(value)) => return Ok(LiveExpr::Bool(value)),
            _ => {}
        }
        if opcode == 0 {
            return leaf_by_level(tool, node, con, tool.get_level_bound(node, con));
        }
    }
    match opcode {
        OPCODE_BE => expand_quantifier(tool, node, con, true, ext_mode, false),
        OPCODE_BF => expand_quantifier(tool, node, con, false, ext_mode, allow_arrow),
        OPCODE_CL | OPCODE_LAND => {
            let result = LiveExpr::Conj(translate_all(tool, args, con, ext_mode, allow_arrow)?);
            temporal_or_level(tool, node, con, result)
        }
        OPCODE_DL | OPCODE_LOR => {
            let result = LiveExpr::Disj(translate_all(tool, args, con, ext_mode, false)?);
            temporal_or_level(tool, node, con, result)
        }
        OPCODE_ITE => {
            let guard = ast_to_live(tool, args[0], con, ext_mode, false)?;
            let if_true = ast_to_live(tool, args[1], con, ext_mode, false)?;
            let if_false = ast_to_live(tool, args[2], con, ext_mode, false)?;
            let result = LiveExpr::Disj(vec![
                LiveExpr::Conj(vec![guard.clone(), if_true]),
                LiveExpr::Conj(vec![LiveExpr::Neg(Box::new(guard)), if_false]),
            ]);
            temporal_or_level(tool, node, con, result)
        }
        OPCODE_LNOT => {
            let body = ast_to_live(tool, args[0], con, ext_mode, false)?;
            temporal_or_level(tool, node, con, LiveExpr::Neg(Box::new(body)))
        }
        OPCODE_IMPLIES => {
            let left = ast_to_live(tool, args[0], con, ext_mode, false)?;
            let right = ast_to_live(tool, args[1], con, ext_mode, allow_arrow)?;
            let result = LiveExpr::Disj(vec![LiveExpr::Neg(Box::new(left)), right]);
            temporal_or_level(tool, node, con, result)
        }
        OPCODE_ARROW => {
            if !ext_mode || !allow_arrow {
                return fail_params(ec::TLC_LIVE_CANNOT_HANDLE_FORMULA, &[tool.node_text(node)]);
            }
            let left = ast_to_live(tool, args[0], con, true, true)?;
            let right = ast_to_live(tool, args[1], con, true, true)?;
            Ok(LiveExpr::Disj(vec![LiveExpr::Neg(Box::new(left)), right]))
        }
        OPCODE_PRIME => Ok(LiveExpr::Action(node, con.clone(), 0, None)),
        OPCODE_SF => {
            // `<>[]-EN<A>_e \/ []<><A>_e`: o subscrito `e` é o primeiro argumento.
            let subscript = Some(args[0]);
            let enabled = LiveExpr::Neg(Box::new(LiveExpr::StateEnabled(
                args[1],
                con.clone(),
                0,
                subscript,
            )));
            let action = LiveExpr::Action(args[1], con.clone(), 0, subscript);
            Ok(LiveExpr::Disj(vec![
                LiveExpr::Even(Box::new(LiveExpr::All(Box::new(enabled)))),
                LiveExpr::All(Box::new(LiveExpr::Even(Box::new(action)))),
            ]))
        }
        OPCODE_WF => {
            // `[]<>(-EN<A>_e \/ <A>_e)`.
            let subscript = Some(args[0]);
            let enabled = LiveExpr::Neg(Box::new(LiveExpr::StateEnabled(
                args[1],
                con.clone(),
                0,
                subscript,
            )));
            let action = LiveExpr::Action(args[1], con.clone(), 0, subscript);
            Ok(LiveExpr::All(Box::new(LiveExpr::Even(Box::new(
                LiveExpr::Disj(vec![enabled, action]),
            )))))
        }
        OPCODE_LEADTO => {
            let left = ast_to_live(tool, args[0], con, ext_mode, false)?;
            let right = ast_to_live(tool, args[1], con, ext_mode, false)?;
            Ok(LiveExpr::All(Box::new(LiveExpr::Disj(vec![
                LiveExpr::Neg(Box::new(left)),
                LiveExpr::Even(Box::new(right)),
            ]))))
        }
        OPCODE_BOX => Ok(LiveExpr::All(Box::new(ast_to_live(
            tool,
            args[0],
            con,
            ext_mode,
            allow_arrow,
        )?))),
        OPCODE_DIAMOND => Ok(LiveExpr::Even(Box::new(ast_to_live(
            tool, args[0], con, ext_mode, false,
        )?))),
        // `<<A>>_v`: o subscrito `v` é o segundo argumento e decide o stuttering.
        OPCODE_AA => Ok(LiveExpr::Action(args[0], con.clone(), 0, Some(args[1]))),
        OPCODE_NOP => ast_to_live(tool, args[0], con, ext_mode, allow_arrow),
        OPCODE_ENABLED => Ok(LiveExpr::StateEnabled(node, con.clone(), 0, None)),
        _ => leaf_by_level(tool, node, con, tool.get_level_bound(node, con)),
    }
}

fn expand_user_operator(
    tool: &ToolInner,
    node: Nid,
    con: &Context,
    def: Nid,
    ext_mode: bool,
    allow_arrow: bool,
) -> VResult<Option<LiveExpr>> {
    let Some(formals) = tool.sema.op_def(def).params.as_deref() else {
        return Ok(None);
    };
    let args = &tool.sema.op_appl(node).operands;
    let empty = tool.empty_state();
    let mut con1 = con.clone();
    for (index, arg) in args.iter().enumerate() {
        let Some(formal) = formals.get(index) else {
            return Ok(None);
        };
        let value = tool.eval(*arg, con, &empty, Some(&empty), eval_control::CLEAR)?;
        con1.push(*formal, Obj::Value(value));
    }
    let result = ast_to_live(
        tool,
        tool.sema.op_def(def).body,
        &con1,
        ext_mode,
        allow_arrow,
    )?;
    let level = result.level();
    if level > 2 {
        return Ok(Some(result));
    }
    Ok(Some(ast_to_live_level(tool, node, con, level)?))
}

fn expand_quantifier(
    tool: &ToolInner,
    node: Nid,
    con: &Context,
    disjunction: bool,
    ext_mode: bool,
    allow_arrow: bool,
) -> VResult<LiveExpr> {
    let body = tool.sema.op_appl(node).operands[0];
    let empty = tool.empty_state();
    let result = (|| {
        let mut contexts = tool.contexts(node, con, &empty, Some(&empty), eval_control::CLEAR)?;
        let mut items = Vec::new();
        while let Some(con1) = contexts.next_context()? {
            items.push(ast_to_live(tool, body, &con1, ext_mode, allow_arrow)?);
        }
        let result = if disjunction {
            LiveExpr::Disj(items)
        } else {
            LiveExpr::Conj(items)
        };
        temporal_or_level(tool, node, con, result)
    })();
    match result {
        Ok(value) => Ok(value),
        Err(_) => leaf_by_level(tool, node, con, tool.get_level_bound(node, con)),
    }
}

fn translate_all(
    tool: &ToolInner,
    args: &[Nid],
    con: &Context,
    ext_mode: bool,
    allow_arrow: bool,
) -> VResult<Vec<LiveExpr>> {
    args.iter()
        .map(|arg| ast_to_live(tool, *arg, con, ext_mode, allow_arrow))
        .collect()
}

fn temporal_or_level(
    tool: &ToolInner,
    node: Nid,
    con: &Context,
    result: LiveExpr,
) -> VResult<LiveExpr> {
    let level = result.level();
    if level > 2 {
        return Ok(result);
    }
    ast_to_live_level(tool, node, con, level)
}

fn leaf_by_level(tool: &ToolInner, node: Nid, con: &Context, level: i32) -> VResult<LiveExpr> {
    ast_to_live_level(tool, node, con, level)
}

fn ast_to_live_level(tool: &ToolInner, node: Nid, con: &Context, level: i32) -> VResult<LiveExpr> {
    match level {
        0 => {
            let empty = tool.empty_state();
            match tool.eval(node, con, &empty, Some(&empty), eval_control::CLEAR)? {
                Value::Bool(value) => Ok(LiveExpr::Bool(value)),
                _ => fail_params(
                    ec::TLC_EXPECTED_VALUE,
                    &["boolean".to_string(), tool.node_text(node)],
                ),
            }
        }
        1 => Ok(LiveExpr::State(node, con.clone(), 0, None)),
        2 => Ok(LiveExpr::Action(node, con.clone(), 0, None)),
        _ => fail_params(ec::TLC_LIVE_CANNOT_HANDLE_FORMULA, &[tool.node_text(node)]),
    }
}

#[cfg(test)]
mod tests {
    use tla_eval::lock::lock;

    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    use tla_eval::spec::{construct, SpecSource};
    use tla_eval::tool::Tool;
    use tla_value::Fp64;

    use super::*;

    static NEXT_ID: AtomicU32 = AtomicU32::new(0);

    fn tool_with_property(property: &str) -> (Tool, tla_intern::Exclusive) {
        let gate = tla_intern::exclusive();
        tla_intern::reset();
        let dir = std::env::temp_dir().join(format!(
            "tlars-live-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).expect("pasta da spec");
        let text = format!(
            concat!(
                "---- MODULE Tiny ----\n",
                "EXTENDS Naturals, TLC\n",
                "VARIABLE x\n",
                "Init == x = 0\n",
                "Next == x' = x + 1\n",
                "Op(y) == <> (y = 1)\n",
                "Two(n) == <<n, n>>\n",
                "Ev(k) == <> (k[1] = k[2])\n",
                "Prop == {}\n",
                "====\n"
            ),
            property
        );
        fs::write(dir.join("Tiny.tla"), text).expect("escrever a spec");
        let source = SpecSource {
            spec_dir: dir,
            root_name: "Tiny".to_string(),
            config_text: concat!("INIT Init\n", "NEXT Next\n", "PROPERTY Prop\n").to_string(),
            standard_modules: None,
        };
        let tool = construct(&source, Fp64::from_index(0).expect("fp64")).expect("construir");
        (tool, gate)
    }

    fn translate(tool: &ToolInner) -> Vec<LiveExpr> {
        let mut actions = lock(&tool.spec).implied_temporals.clone();
        actions.extend(lock(&tool.spec).implied_inits.clone());
        actions
            .iter()
            .map(|(action, _)| from_action(tool, action).expect("traduzir"))
            .collect()
    }

    #[test]
    fn lead_to_becomes_all_disjunction_with_eventually() {
        let (tool, _gate) = tool_with_property("x = 0 ~> x = 1");
        let expressions = translate(&tool);
        let LiveExpr::All(body) = &expressions[0] else {
            panic!("forma errada: {:?}", expressions[0]);
        };
        let LiveExpr::Disj(disj) = body.as_ref() else {
            panic!("sem disjunção: {body:?}");
        };
        assert!(matches!(disj[0], LiveExpr::Neg(_)));
        assert!(matches!(disj[1], LiveExpr::Even(_)));
    }

    #[test]
    fn enabled_keeps_its_node_and_context() {
        let (tool, _gate) = tool_with_property("ENABLED(x' = x + 1)");
        let expressions = translate(&tool);
        assert!(expressions
            .iter()
            .any(|expr| matches!(expr, LiveExpr::StateEnabled(_, _, _, _))));
    }

    #[test]
    fn quantifiers_expand_with_their_contexts() {
        let (exists, gate) = tool_with_property(r"\E d \in 1..2 : <>(x = d)");
        assert!(translate(&exists)
            .iter()
            .any(|expr| matches!(expr, LiveExpr::Disj(_))));
        drop(gate);
        let (forall, _gate) = tool_with_property(r"\A d \in 1..2 : [](x >= d)");
        assert!(translate(&forall)
            .iter()
            .any(|expr| matches!(expr, LiveExpr::Conj(_))));
    }

    #[test]
    fn a_user_operator_expands_before_the_level_fallback() {
        let (tool, _gate) = tool_with_property("Op(0)");
        assert!(translate(&tool)
            .iter()
            .any(|expr| matches!(expr, LiveExpr::Even(_))));
    }

    #[test]
    fn an_operator_argument_is_kept_after_its_first_read() {
        let (tool, _gate) = tool_with_property("Ev(Two(PrintT(\"live-arg\")))");
        tla_msg::sink::reset();
        let expressions = translate(&tool);
        let printed = tla_msg::sink::take();
        assert!(expressions
            .iter()
            .any(|expr| matches!(expr, LiveExpr::Even(_))));
        let reads = printed
            .iter()
            .filter(|line| line.contains("live-arg"))
            .count();
        assert_eq!(reads, 1);
    }

    #[test]
    fn arrow_keeps_the_java_level_error() {
        let (tool, _gate) = tool_with_property("x = 0 -+-> x = 1");
        let action = lock(&tool.spec).implied_temporals[0].0.clone();
        let error = from_action(&tool, &action).expect_err("arrow temporal");
        assert_eq!(error.code, ec::TLC_LIVE_CANNOT_HANDLE_FORMULA);
    }
}
