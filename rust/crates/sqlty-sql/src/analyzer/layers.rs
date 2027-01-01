use std::rc::Rc;

use rustc_hash::FxHashMap;

pub(super) type ByColumn<T> = FxHashMap<String, FxHashMap<String, T>>;

const DEPTH: usize = 8;

#[derive(Clone)]
struct Layer<T> {
    top: ByColumn<T>,
    below: Option<Rc<Layer<T>>>,
    depth: usize,
}

impl<T> Default for Layer<T> {
    fn default() -> Self {
        Layer {
            top: ByColumn::default(),
            below: None,
            depth: 1,
        }
    }
}

#[derive(Clone)]
pub(super) struct Layers<T>(Rc<Layer<T>>);

impl<T> Default for Layers<T> {
    fn default() -> Self {
        Layers(Rc::default())
    }
}

impl<T: Clone + PartialEq> PartialEq for Layers<T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.flat() == other.flat()
    }
}

impl<T: Clone + Eq> Eq for Layers<T> {}

impl<T> Layers<T> {
    fn maps(&self) -> impl Iterator<Item = &ByColumn<T>> {
        std::iter::successors(Some(&*self.0), |layer| layer.below.as_deref())
            .map(|layer| &layer.top)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.maps().all(FxHashMap::is_empty)
    }

    pub(super) fn get(&self, reference: &str, column: &str) -> Option<&T> {
        self.maps()
            .find_map(|columns| columns.get(reference)?.get(column))
    }

    pub(super) fn has(&self, reference: &str, column: &str) -> bool {
        self.get(reference, column).is_some()
    }
}

impl Layers<()> {
    pub(super) fn columns<'a>(&'a self, reference: &'a str) -> impl Iterator<Item = &'a str> {
        (self.maps())
            .filter_map(move |columns| columns.get(reference))
            .flatten()
            .map(|(column, ())| column.as_str())
    }
}

impl<T: Clone> Layers<T> {
    fn flat(&self) -> ByColumn<T> {
        let mut maps: Vec<&ByColumn<T>> = self.maps().collect();
        let mut flat = maps.pop().cloned().unwrap_or_default();
        for columns in maps.into_iter().rev() {
            (columns.clone().into_iter()).for_each(|(reference, columns)| {
                flat.entry(reference).or_default().extend(columns);
            });
        }
        flat
    }

    fn writable(&mut self) -> &mut ByColumn<T> {
        if Rc::get_mut(&mut self.0).is_none() {
            self.0 = Rc::new(match self.0.depth < DEPTH {
                true => Layer {
                    below: Some(Rc::clone(&self.0)),
                    depth: self.0.depth + 1,
                    ..Layer::default()
                },
                false => Layer {
                    top: self.flat(),
                    ..Layer::default()
                },
            });
        }
        &mut Rc::make_mut(&mut self.0).top
    }

    pub(super) fn insert(&mut self, reference: String, column: String, value: T) {
        let columns = self.writable().entry(reference).or_default();
        columns.insert(column, value);
    }

    pub(super) fn rename(&mut self, hides: impl Fn(&str) -> bool, name: impl Fn(String) -> String) {
        if self.maps().flatten().any(|(r, _)| hides(r)) {
            let named = self.flat().into_iter().map(|(r, known)| (name(r), known));
            self.0 = Rc::new(Layer {
                top: named.collect(),
                ..Layer::default()
            });
        }
    }
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;

    #[test]
    fn shared_layers_keep_what_each_copy_learned() {
        let mut known = Layers::default();
        let copies: Vec<Layers<usize>> = (0..3 * DEPTH)
            .map(|i| {
                known.insert("t".into(), format!("c{i}"), i);
                known.insert("t".into(), "last".into(), i);
                known.clone()
            })
            .collect();
        for (i, copy) in copies.iter().enumerate() {
            assert!(copy.0.depth <= DEPTH);
            assert_eq!(copy.get("t", "last"), Some(&i));
            assert_eq!(copy.get("t", "c0"), Some(&0));
            assert!(!copy.has("t", &format!("c{}", i + 1)));
        }
    }
}
