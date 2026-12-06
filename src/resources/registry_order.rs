use std::collections::VecDeque;

#[derive(Clone, Debug)]
pub(crate) struct RegistryOrder {
    buckets: Vec<VecDeque<(u64, String)>>,
    order: Vec<usize>,
    len: usize,
}

impl RegistryOrder {
    pub(crate) fn new() -> Self {
        Self {
            buckets: vec![VecDeque::new(); 8],
            order: Vec::new(),
            len: 0,
        }
    }

    pub(crate) fn insert(&mut self, name: String) {
        if self.len == self.buckets.len() {
            self.grow();
        }
        self.place(windows_string_hash(&name), name);
        self.len += 1;
    }

    pub(crate) fn remove(&mut self, name: &str) {
        let hash = windows_string_hash(name);
        let index = self.index(hash);
        let bucket = &mut self.buckets[index];
        if let Some(position) = bucket.iter().position(|(_, entry)| entry == name) {
            bucket.remove(position);
            self.len -= 1;
            if bucket.is_empty() {
                self.order.retain(|&bucket| bucket != index);
            }
        }
    }

    #[cfg(test)]
    pub(super) fn into_names(mut self) -> Vec<String> {
        self.order
            .into_iter()
            .flat_map(|index| std::mem::take(&mut self.buckets[index]))
            .map(|(_, name)| name)
            .collect()
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.order
            .iter()
            .flat_map(|&index| &self.buckets[index])
            .map(|(_, name)| name.as_str())
    }

    fn grow(&mut self) {
        let current = self.buckets.len();
        let count = if current < 512 {
            current * 8
        } else {
            current * 2
        };
        let mut previous = std::mem::replace(&mut self.buckets, vec![VecDeque::new(); count]);
        for index in std::mem::take(&mut self.order) {
            for (hash, name) in previous[index].drain(..) {
                self.place(hash, name);
            }
        }
    }

    fn index(&self, hash: u64) -> usize {
        hash as usize & (self.buckets.len() - 1)
    }

    fn place(&mut self, hash: u64, name: String) {
        let index = self.index(hash);
        let bucket = &mut self.buckets[index];
        if bucket.is_empty() {
            self.order.push(index);
        }
        bucket.push_front((hash, name));
    }
}

fn windows_string_hash(name: &str) -> u64 {
    name.bytes().fold(14_695_981_039_346_656_037, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(1_099_511_628_211)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maintains_bucket_order_across_collisions_and_removal() {
        let mut order = RegistryOrder::new();
        for name in ["native_parity", "chat", "monitor", "webpack", "yarn"] {
            order.insert(name.to_owned());
        }
        order.remove("monitor");
        order.insert("monitor".to_owned());
        assert_eq!(
            order.into_names(),
            ["native_parity", "yarn", "chat", "webpack", "monitor"]
        );
    }

    #[test]
    fn rehashes_at_windows_load_thresholds() {
        let mut order = RegistryOrder::new();
        for index in 0..513 {
            order.insert(format!("resource{index}"));
            let expected = match index {
                0..8 => 8,
                8..64 => 64,
                64..512 => 512,
                _ => 1024,
            };
            assert_eq!(order.buckets.len(), expected);
        }
        let names = order.into_names();
        assert_eq!(names.len(), 513);
        assert_eq!(
            names
                .into_iter()
                .collect::<std::collections::HashSet<_>>()
                .len(),
            513
        );
    }
}
