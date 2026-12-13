//! A table lives for one elaboration. Node IDs identify a definition in its
//! library and preprocessing snapshot. Keep all bit planes in the key.
//! Two sibling instances can share a specialization without sharing a path.
use super::{sv::Constants, Env};
use std::{collections::BTreeMap, sync::Arc};

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    node: usize,
    architecture: Option<usize>,
    integers: Env,
    constants: Arc<Constants>,
}
#[derive(Default)]
pub struct Specializations(BTreeMap<Key, usize>);

impl Specializations {
    pub fn intern(
        &mut self,
        node: usize,
        architecture: Option<usize>,
        integers: &Env,
        constants: &Constants,
    ) -> (usize, Arc<Constants>) {
        let key = Key {
            node,
            architecture,
            integers: integers.clone(),
            constants: Arc::new(constants.clone()),
        };
        if let Some((key, &id)) = self.0.get_key_value(&key) {
            return (id, key.constants.clone());
        }
        let id = self.0.len();
        let constants = key.constants.clone();
        self.0.insert(key, id);
        (id, constants)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::sv::BitVector;
    #[test]
    fn distinguish_width_unknowns_and_architectures() {
        let mut table = Specializations::default();
        let mut env = Constants::default();
        for (i, text) in [
            "128'hx",
            "128'hz",
            "128'd0",
            "32'd0",
            "128'h10000000000000000000000000",
        ]
        .iter()
        .enumerate()
        {
            env.vectors
                .insert("P".to_string(), BitVector::literal(text).unwrap());
            let (id, first) = table.intern(0, None, &Env::new(), &env);
            assert_eq!(id, i);
            assert!(Arc::ptr_eq(
                &first,
                &table.intern(0, None, &Env::new(), &env).1
            ));
        }
        assert_eq!(table.intern(0, Some(2), &Env::new(), &env).0, 5);
        assert_eq!(table.intern(1, None, &Env::new(), &env).0, 6);
    }
}
