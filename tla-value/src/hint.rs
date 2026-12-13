use crate::value::Value;

impl Value {
    pub fn size_hint(&self) -> Option<f64> {
        match self {
            Value::Set(set) => Some(set.raw_len() as f64),
            Value::Interval(interval) => Some(if interval.high < interval.low {
                0.0
            } else {
                (i64::from(interval.high) - i64::from(interval.low) + 1) as f64
            }),
            Value::SetOfFcns(set) => Some(set.range.size_hint()?.powf(set.domain.size_hint()?)),
            Value::SetOfTuples(set) => product(&set.sets),
            Value::SetOfRcds(set) => product(&set.values),
            Value::Subset(set) => Some(2f64.powf(set.set.size_hint()?)),
            _ => None,
        }
    }
}

fn product(sets: &[Value]) -> Option<f64> {
    sets.iter()
        .try_fold(1.0, |acc, set| Some(acc * set.size_hint()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ints(count: i32) -> Value {
        Value::Interval(crate::interval::Interval::new(1, count))
    }

    #[test]
    fn an_interval_and_an_enumerated_set_report_their_length() {
        assert_eq!(ints(7).size_hint(), Some(7.0));
        assert_eq!(ints(0).size_hint(), Some(0.0));
        let set = Value::set(vec![Value::Int(1), Value::Int(2)], false);
        assert_eq!(set.size_hint(), Some(2.0));
    }

    #[test]
    fn a_function_set_grows_as_range_to_the_power_of_domain() {
        let value = Value::set_of_fcns(ints(5), ints(121));
        let hint = value.size_hint().expect("tamanho");
        assert!((hint - 25_937_424_601.0).abs() < 1.0, "{hint}");
    }

    #[test]
    fn products_and_subsets_combine_the_parts() {
        let tuples = Value::set_of_tuples(vec![ints(3), ints(4)]);
        assert_eq!(tuples.size_hint(), Some(12.0));
        assert_eq!(Value::subset(ints(10)).size_hint(), Some(1024.0));
    }

    #[test]
    fn a_value_that_is_not_a_known_set_has_no_hint() {
        assert_eq!(Value::Int(3).size_hint(), None);
        assert_eq!(Value::cup(ints(2), ints(2)).size_hint(), None);
    }
}
