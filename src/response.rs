//! Response shaping helpers for batch calls.
use serde_json::Value;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BudgetStats {
    pub bytes_in: usize,
    pub bytes_out: usize,
    pub truncated: bool,
}

/// Select paths from objects, including objects inside result lists.
pub fn project_json_fields(text: &str, fields: &[String]) -> Option<String> {
    if fields.is_empty() {
        return None;
    }
    let mut value: Value = serde_json::from_str(text).ok()?;
    let paths: Vec<_> = fields.iter().map(String::as_str).collect();
    project(&mut value, &paths, true);
    Some(value.to_string())
}

fn project(value: &mut Value, paths: &[&str], root: bool) {
    match value {
        Value::Array(items) => {
            for item in items {
                project(item, paths, false);
            }
        }
        Value::Object(map) => {
            let list = |v: &Value| v.as_array().is_some_and(|a| a.iter().all(Value::is_object));
            let wrapper = root && map.values().any(list);
            map.retain(|key, val| {
                if paths.contains(&key.as_str()) {
                    return true;
                }
                let nested: Vec<_> = paths
                    .iter()
                    .filter_map(|p| p.strip_prefix(key.as_str())?.strip_prefix('.'))
                    .collect();
                if !nested.is_empty() && (val.is_array() || val.is_object()) {
                    project(val, &nested, false);
                    return true;
                }
                if wrapper && list(val) {
                    project(val, paths, false);
                    return true;
                }
                wrapper && !val.is_object() && !val.is_array()
            });
        }
        _ => {}
    }
}

/// Fully fund small responses, then divide the remainder by response size,
/// fixing each minimum before distributing the remaining proportional shares.
pub fn allocate_batch_budgets(
    item_sizes: &[usize],
    total_budget: usize,
    min_per_item: usize,
) -> Vec<usize> {
    let mut order: Vec<_> = (0..item_sizes.len()).collect();
    order.sort_by_key(|&i| item_sizes[i]);
    let mut weight: u128 = item_sizes.iter().map(|&s| s as u128).sum();
    let mut remaining = total_budget;
    let mut out = vec![0; order.len()];
    let mut small = true;
    for (pos, &i) in order.iter().enumerate() {
        let size = item_sizes[i];
        let fair = remaining / (order.len() - pos);
        small &= size <= fair;
        let share = if small {
            size
        } else {
            let proportional = (remaining as u128 * size as u128 / weight) as usize;
            proportional.max(min_per_item.min(fair)).min(size)
        };
        out[i] = share;
        remaining -= share;
        weight -= size as u128;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn check(input: Value, fields: &[&str], expected: Value) {
        let fields = fields.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            project_json_fields(&input.to_string(), &fields).unwrap(),
            expected.to_string()
        );
    }

    #[test]
    fn paths_and_arrays() {
        check(
            json!({"user":{"email":"a","name":"b","id":3},"other":1}),
            &["user.email", "user.id"],
            json!({"user":{"email":"a","id":3}}),
        );
        check(
            json!([{"id":1,"extra":2},{"other":3}]),
            &["id"],
            json!([{"id":1},{}]),
        );
        check(
            json!({"a":{"b":1},"x":2}),
            &["a.b", "a"],
            json!({"a":{"b":1}}),
        );
    }

    #[test]
    fn metadata_and_lists() {
        let input = json!({"items":[{"id":1,"x":2}],"next":"abc","count":1,"other":{"x":1}});
        for path in ["id", "items.id"] {
            check(
                input.clone(),
                &[path],
                json!({"items":[{"id":1}],"next":"abc","count":1}),
            );
        }
        check(
            json!({"items":[],"next":null}),
            &["id"],
            json!({"items":[],"next":null}),
        );
    }

    #[test]
    fn fallback() {
        assert_eq!(project_json_fields("{}", &[]), None);
        assert_eq!(project_json_fields("plain", &["id".into()]), None);
        check(json!(42), &["id"], json!(42));
    }

    #[test]
    fn shares() {
        let alloc = allocate_batch_budgets;
        assert_eq!(alloc(&[], 10, 1), vec![0usize; 0]);
        assert_eq!(alloc(&[200, 10, 100], 100, 10), [60, 10, 30]);
        assert_eq!(alloc(&[200, 10, 100], 100, 40), [50, 10, 40]);
        assert_eq!(alloc(&[0, 10, 20], 100, 40), [0, 10, 20]);
        assert_eq!(alloc(&[10, 10, 10], 2, 5), [0, 1, 1]);
        assert_eq!(
            alloc(&[usize::MAX; 2], usize::MAX, 1).iter().sum::<usize>(),
            usize::MAX
        );
    }

    #[test]
    fn conserves_budget() {
        for total in 0..80 {
            for min in 0..12 {
                let sizes = [0, 17, 2, 31, 6];
                let shares = allocate_batch_budgets(&sizes, total, min);
                assert_eq!(shares.iter().sum::<usize>(), total.min(56));
                let feasible = sizes.iter().map(|&s| s.min(min)).sum::<usize>() <= total;
                for (share, size) in shares.into_iter().zip(sizes) {
                    assert!(share <= size);
                    if feasible {
                        assert!(share >= min.min(size));
                    }
                }
            }
        }
    }
}
