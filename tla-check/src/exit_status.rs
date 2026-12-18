//! O código de saída do TLC para um código de erro: `EC.ExitStatus.errorConstantToExitStatus`.
//!
//! Derivado de `tlc2/output/EC.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use tla_msg::ec;

pub const SUCCESS: i32 = 0;
pub const VIOLATION_ASSUMPTION: i32 = 10;
pub const VIOLATION_DEADLOCK: i32 = 11;
pub const VIOLATION_SAFETY: i32 = 12;
pub const VIOLATION_LIVENESS: i32 = 13;
pub const VIOLATION_ASSERT: i32 = 14;
pub const FAILURE_SPEC_EVAL: i32 = 75;
pub const FAILURE_SAFETY_EVAL: i32 = 76;
pub const FAILURE_LIVENESS_EVAL: i32 = 77;
pub const ERROR_SPEC_PARSE: i32 = 150;
pub const ERROR_CONFIG_PARSE: i32 = 151;
pub const ERROR: i32 = 255;

/// `errorConstantToExitStatus(ec)`: o que `System.exit` recebe no fim do `TLC.process`.
pub fn exit_status(code: i32) -> i32 {
    match code {
        ec::NO_ERROR => SUCCESS,
        ec::TLC_LIVE_FORMULA_TAUTOLOGY => FAILURE_LIVENESS_EVAL,
        ec::TLC_STATE_NOT_COMPLETELY_SPECIFIED_NEXT
        | ec::TLC_STATES_AND_NO_NEXT_ACTION
        | ec::TLC_NESTED_EXPRESSION
        | ec::TLC_FINGERPRINT_EXCEPTION => FAILURE_SPEC_EVAL,
        ec::TLC_INVARIANT_EVALUATION_FAILED | ec::TLC_INVARIANT_VIOLATED_LEVEL => {
            FAILURE_SAFETY_EVAL
        }
        ec::TLC_INVARIANT_VIOLATED_INITIAL | ec::TLC_INVARIANT_VIOLATED_BEHAVIOR => {
            VIOLATION_SAFETY
        }
        ec::TLC_ACTION_PROPERTY_VIOLATED_BEHAVIOR
        | ec::TLC_ACTION_PROPERTY_EVALUATION_FAILED
        | ec::TLC_TEMPORAL_PROPERTY_VIOLATED
        | ec::TLC_PROPERTY_VIOLATED_INITIAL => VIOLATION_LIVENESS,
        ec::TLC_DEADLOCK_REACHED => VIOLATION_DEADLOCK,
        ec::TLC_ASSUMPTION_FALSE
        | ec::TLC_ASSUMPTION_EVALUATION_ERROR
        | tla_msg::tlc18::TLC_POSTCONDITION_FALSE
        | tla_msg::tlc18::TLC_POSTCONDITION_EVALUATION_ERROR => VIOLATION_ASSUMPTION,
        ec::TLC_VALUE_ASSERT_FAILED => VIOLATION_ASSERT,
        ec::TLC_CONFIG_VALUE_NOT_ASSIGNED_TO_CONSTANT_PARAM
        | ec::TLC_CONFIG_RHS_ID_APPEARED_AFTER_LHS_ID
        | ec::TLC_CONFIG_WRONG_SUBSTITUTION
        | ec::TLC_CONFIG_WRONG_SUBSTITUTION_NUMBER_OF_ARGS
        | ec::TLC_CONFIG_UNDEFINED_OR_NO_OPERATOR
        | ec::TLC_CONFIG_SUBSTITUTION_NON_CONSTANT
        | ec::TLC_CONFIG_ID_DOES_NOT_APPEAR_IN_SPEC
        | ec::TLC_CONFIG_NOT_BOTH_SPEC_AND_INIT
        | ec::TLC_CONFIG_ID_REQUIRES_NO_ARG
        | ec::TLC_CONFIG_SPECIFIED_NOT_DEFINED
        | ec::TLC_CONFIG_ID_HAS_VALUE
        | ec::TLC_CONFIG_MISSING_INIT
        | ec::TLC_CONFIG_MISSING_NEXT
        | ec::TLC_CONFIG_ID_MUST_NOT_BE_CONSTANT
        | ec::TLC_CONFIG_OP_NO_ARGS
        | ec::TLC_CONFIG_OP_NOT_IN_SPEC
        | ec::TLC_CONFIG_OP_IS_EQUAL
        | ec::TLC_CONFIG_SPEC_IS_TRIVIAL
        | ec::TLC_CANT_HANDLE_SUBSCRIPT
        | ec::TLC_CANT_HANDLE_CONJUNCT
        | ec::TLC_CANT_HANDLE_TOO_MANY_NEXT_STATE_RELS
        | ec::TLC_CONFIG_PROPERTY_NOT_CORRECTLY_DEFINED
        | ec::TLC_CONFIG_OP_ARITY_INCONSISTENT
        | ec::TLC_CONFIG_NO_STATE_TYPE
        | ec::TLC_CANT_HANDLE_REAL_NUMBERS
        | ec::TLC_NO_MODULES => ERROR_CONFIG_PARSE,
        ec::TLC_PARSING_FAILED2 | ec::TLC_PARSING_FAILED => ERROR_SPEC_PARSE,
        _ => ERROR,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn violations_failures_and_errors_map_to_the_documented_exit_statuses() {
        assert_eq!(exit_status(ec::NO_ERROR), 0);
        assert_eq!(exit_status(ec::TLC_INVARIANT_VIOLATED_BEHAVIOR), 12);
        assert_eq!(exit_status(ec::TLC_INVARIANT_VIOLATED_INITIAL), 12);
        assert_eq!(exit_status(ec::TLC_DEADLOCK_REACHED), 11);
        assert_eq!(exit_status(ec::TLC_ASSUMPTION_FALSE), 10);
        assert_eq!(exit_status(tla_msg::tlc18::TLC_POSTCONDITION_FALSE), 10);
        assert_eq!(
            exit_status(tla_msg::tlc18::TLC_POSTCONDITION_EVALUATION_ERROR),
            10
        );
        assert_eq!(exit_status(ec::TLC_VALUE_ASSERT_FAILED), 14);
        assert_eq!(exit_status(ec::TLC_NESTED_EXPRESSION), 75);
        assert_eq!(exit_status(ec::TLC_INVARIANT_EVALUATION_FAILED), 76);
        assert_eq!(exit_status(ec::TLC_PROPERTY_VIOLATED_INITIAL), 13);
        assert_eq!(exit_status(ec::TLC_ACTION_PROPERTY_VIOLATED_BEHAVIOR), 13);
        assert_eq!(exit_status(ec::TLC_CONFIG_MISSING_NEXT), 151);
        assert_eq!(exit_status(ec::TLC_PARSING_FAILED2), 150);
    }

    #[test]
    fn a_code_outside_the_table_is_the_generic_error() {
        assert_eq!(exit_status(ec::GENERAL), 255);
        assert_eq!(exit_status(ec::TLC_EXPECTED_VALUE), 255);
    }
}
