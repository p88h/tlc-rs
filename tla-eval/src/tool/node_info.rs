use tla_sema::graph::Nid;
use tla_value::Value;

use crate::obj::Obj;

pub(crate) const NODE_FLAG_IS_OP_DEF: u8 = 1 << 0;
pub(crate) const NODE_FLAG_HAS_AT: u8 = 1 << 1;
pub(crate) const NODE_FLAG_TAIL_METHOD: u8 = 1 << 2;
pub(crate) const NODE_FLAG_CLOSED_PURE: u8 = 1 << 3;

pub(crate) struct NodeInfo {
    pub kind: i32,
    pub op_body: Nid,
    pub tail: Option<Obj>,
    pub thm_body: Nid,
    pub var_slot: Option<u32>,
    pub appl_var: Option<Nid>,
    pub appl_var_slot: Option<(Nid, u32)>,
    pub primed_var_slot: Option<(Nid, u32)>,
    pub appl_opcode: u8,
    pub flags: u8,
    pub let_pure_mask: u64,
    pub let_strict_mask: u64,
    pub pure_params: Option<Box<[Nid]>>,
    pub strict_if_concrete: Option<Box<crate::tool::strict_cond::StrictIfConcrete>>,
    pub let_plan: Option<crate::tool::direct_fcn::LetGuardPlan>,
    pub direct_fcn: Option<crate::tool::direct_fcn::DirectFcn>,
    pub bit_set: Option<crate::tool::bitset::BitSet64>,
    pub strict_params: Option<(u8, [Nid; 8], u8)>,
    pub literal: Option<Value>,
    pub compiled: Option<crate::tool::compiled::CompiledOp>,
    pub state_pred: Option<std::sync::Arc<crate::tool::state_ir::CompiledPred>>,
}

impl NodeInfo {
    #[inline]
    pub(crate) fn opcode(&self) -> i32 {
        i32::from(self.appl_opcode)
    }

    #[inline]
    pub(crate) fn is_op_def(&self) -> bool {
        (self.flags & NODE_FLAG_IS_OP_DEF) != 0
    }

    #[inline]
    pub(crate) fn has_at(&self) -> bool {
        (self.flags & NODE_FLAG_HAS_AT) != 0
    }

    #[inline]
    pub(crate) fn tail_is_method(&self) -> bool {
        (self.flags & NODE_FLAG_TAIL_METHOD) != 0
    }

    #[inline]
    pub(crate) fn is_closed_pure(&self) -> bool {
        (self.flags & NODE_FLAG_CLOSED_PURE) != 0
    }
}
