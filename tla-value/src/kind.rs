//! Os códigos de tipo de valor (`ValueConstants`) e a descrição de cada um (`Value.ValueImage`).
//!
//! Derivado de `tlc2/value/ValueConstants.java e Value.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

pub const BOOLVALUE: u8 = 0;
pub const INTVALUE: u8 = 1;
pub const REALVALUE: u8 = 2;
pub const STRINGVALUE: u8 = 3;
pub const RECORDVALUE: u8 = 4;
pub const SETENUMVALUE: u8 = 5;
pub const SETPREDVALUE: u8 = 6;
pub const TUPLEVALUE: u8 = 7;
pub const FCNLAMBDAVALUE: u8 = 8;
pub const FCNRCDVALUE: u8 = 9;
pub const OPLAMBDAVALUE: u8 = 10;
pub const OPRCDVALUE: u8 = 11;
pub const METHODVALUE: u8 = 12;
pub const SETOFFCNSVALUE: u8 = 13;
pub const SETOFRCDSVALUE: u8 = 14;
pub const SETOFTUPLESVALUE: u8 = 15;
pub const SUBSETVALUE: u8 = 16;
pub const SETDIFFVALUE: u8 = 17;
pub const SETCAPVALUE: u8 = 18;
pub const SETCUPVALUE: u8 = 19;
pub const UNIONVALUE: u8 = 20;
pub const MODELVALUE: u8 = 21;
pub const USERVALUE: u8 = 22;
pub const INTERVALVALUE: u8 = 23;
pub const UNDEFVALUE: u8 = 24;
pub const LAZYVALUE: u8 = 25;
pub const DUMMYVALUE: u8 = 26;

#[inline]
pub const fn is_op_kind(kind: u8) -> bool {
    matches!(kind, OPLAMBDAVALUE | OPRCDVALUE | METHODVALUE)
}

/// `Value.ValueImage[kind]`: a descrição de um tipo de valor, como as mensagens de erro a usam.
pub fn image(kind: u8) -> &'static str {
    match kind {
        BOOLVALUE => "a Boolean value",
        INTVALUE => "an integer",
        REALVALUE => "a real",
        STRINGVALUE => "a string",
        RECORDVALUE => "a record",
        SETENUMVALUE => "a set of the form {e1, ... ,eN}",
        SETPREDVALUE => "a set of the form {x \\in S : expr}",
        TUPLEVALUE => "a tuple",
        FCNLAMBDAVALUE => "a function of the form  [x \\in S |-> expr]",
        FCNRCDVALUE => "a function  of the form (d1 :> e1 @@ ... @@ dN :> eN)",
        OPLAMBDAVALUE => "an operator",
        OPRCDVALUE => "a constant operator",
        METHODVALUE => "a java method",
        SETOFFCNSVALUE => "a set of the form [S -> T]",
        SETOFRCDSVALUE => "a set of the form [d1 : S1, ... , dN : SN]",
        SETOFTUPLESVALUE => "a cartesian product",
        SUBSETVALUE => "a set of the form SUBSET S",
        SETDIFFVALUE => "a set of the form S \\ T",
        SETCAPVALUE => "a set of the form S \\cap T",
        SETCUPVALUE => "a set of the form S \\cup T",
        UNIONVALUE => "a set of the form UNION  S",
        MODELVALUE => "a model value",
        USERVALUE => "a special set constant",
        INTERVALVALUE => "a set of the form i..j",
        UNDEFVALUE => "an undefined value",
        LAZYVALUE => "a value represented in lazy form",
        DUMMYVALUE => "a dummy for not-a-value",
        _ => panic!("ArrayIndexOutOfBoundsException: Index {kind} out of bounds for length 27"),
    }
}

/// O nome completo da classe de Java de um tipo de valor (o que as mensagens do JDK mostram).
pub fn java_class(kind: u8) -> &'static str {
    match kind {
        BOOLVALUE => "tlc2.value.impl.BoolValue",
        INTVALUE => "tlc2.value.impl.IntValue",
        STRINGVALUE => "tlc2.value.impl.StringValue",
        RECORDVALUE => "tlc2.value.impl.RecordValue",
        SETENUMVALUE => "tlc2.value.impl.SetEnumValue",
        SETPREDVALUE => "tlc2.value.impl.SetPredValue",
        TUPLEVALUE => "tlc2.value.impl.TupleValue",
        FCNLAMBDAVALUE => "tlc2.value.impl.FcnLambdaValue",
        FCNRCDVALUE => "tlc2.value.impl.FcnRcdValue",
        OPLAMBDAVALUE => "tlc2.value.impl.OpLambdaValue",
        OPRCDVALUE => "tlc2.value.impl.OpRcdValue",
        METHODVALUE => "tlc2.value.impl.MethodValue",
        SETOFFCNSVALUE => "tlc2.value.impl.SetOfFcnsValue",
        SETOFRCDSVALUE => "tlc2.value.impl.SetOfRcdsValue",
        SETOFTUPLESVALUE => "tlc2.value.impl.SetOfTuplesValue",
        SUBSETVALUE => "tlc2.value.impl.SubsetValue",
        SETDIFFVALUE => "tlc2.value.impl.SetDiffValue",
        SETCAPVALUE => "tlc2.value.impl.SetCapValue",
        SETCUPVALUE => "tlc2.value.impl.SetCupValue",
        UNIONVALUE => "tlc2.value.impl.UnionValue",
        MODELVALUE => "tlc2.value.impl.ModelValue",
        USERVALUE => "tlc2.value.impl.UserValue",
        INTERVALVALUE => "tlc2.value.impl.IntervalValue",
        UNDEFVALUE => "tlc2.value.impl.UndefValue",
        LAZYVALUE => "tlc2.value.impl.LazyValue",
        _ => "tlc2.value.impl.Value",
    }
}
