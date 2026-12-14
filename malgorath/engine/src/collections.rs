use malgorath_stdlib::error::{Diagnostic, ErrorKind, MlgResult, Span};
use malgorath_stdlib::value::Value;
use std::cell::RefCell;
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet, LinkedList, VecDeque};
use std::rc::Rc;

fn value_key(v: &Value) -> String {
    match v {
        Value::Int(i) => format!("i:{}", i),
        Value::I8(i) => format!("i:{}", i),
        Value::I16(i) => format!("i:{}", i),
        Value::I32(i) => format!("i:{}", i),
        Value::I64(i) => format!("i:{}", i),
        Value::U8(u) => format!("i:{}", u),
        Value::U16(u) => format!("i:{}", u),
        Value::U32(u) => format!("i:{}", u),
        Value::U64(u) => format!("i:{}", u),
        Value::Byte(b) => format!("i:{}", b),
        Value::Bool(b) => format!("b:{}", b),
        Value::Char(c) => format!("c:{}", c),
        Value::String(s) => format!("s:{}", s),
        Value::Double(d) => format!("f:{:.12}", d),
        Value::Float(f) => format!("f:{:.6}", f),
        other => format!("v:{}", other),
    }
}

#[derive(Debug, Clone)]
struct HeapEntry {
    score: f64,
    seq: u64,
    val: Value,
    is_min: bool,
}

impl PartialEq for HeapEntry {
    fn eq(&self, other: &Self) -> bool {
        self.seq == other.seq
    }
}
impl Eq for HeapEntry {}

impl PartialOrd for HeapEntry {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for HeapEntry {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let ord = self
            .score
            .partial_cmp(&other.score)
            .unwrap_or(std::cmp::Ordering::Equal);
        if self.is_min {
            ord.reverse().then_with(|| other.seq.cmp(&self.seq))
        } else {
            ord.then_with(|| other.seq.cmp(&self.seq))
        }
    }
}

#[derive(Debug, Clone)]
pub enum CollectionStore {
    Set {
        keys: HashSet<String>,
        items: Vec<Value>,
    },
    Stack(Vec<Value>),
    Queue(VecDeque<Value>),
    Deque(VecDeque<Value>),
    Heap {
        is_min: bool,
        seq: u64,
        heap: BinaryHeap<HeapEntry>,
    },
    SortedMap(BTreeMap<String, Value>),
    LinkedList(LinkedList<Value>),
    Bitset {
        bits: Vec<u64>,
        nbits: usize,
    },
}

/// Реестр обобщённых коллекций языка Malgorath v3.3:
/// `set<T>`, `stack<T>`, `queue<T>`, `deque<T>`, `heap<T>`, `sorted_map<K,V>`, `linked_list<T>`, `bitset`.
#[derive(Debug, Default)]
pub struct CollectionRegistry {
    next_id: u64,
    stores: HashMap<u64, CollectionStore>,
}

impl CollectionRegistry {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            stores: HashMap::new(),
        }
    }

    fn alloc_store(&mut self, kind: &str, store: CollectionStore) -> Value {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.stores.insert(id, store);
        Value::CollectionHandle {
            kind: kind.to_string(),
            id,
        }
    }

    pub fn to_vec(&self, id: u64) -> Option<Vec<Value>> {
        let st = self.stores.get(&id)?;
        match st {
            CollectionStore::Set { items, .. } => Some(items.clone()),
            CollectionStore::Stack(v) => Some(v.clone()),
            CollectionStore::Queue(d) | CollectionStore::Deque(d) => Some(d.iter().cloned().collect()),
            CollectionStore::Heap { heap, .. } => Some(heap.iter().map(|e| e.val.clone()).collect()),
            CollectionStore::SortedMap(m) => Some(m.keys().map(|k| Value::String(k.clone())).collect()),
            CollectionStore::LinkedList(ll) => Some(ll.iter().cloned().collect()),
            CollectionStore::Bitset { bits, nbits } => {
                let mut out = Vec::new();
                for i in 0..*nbits {
                    if (bits[i / 64] >> (i % 64)) & 1 == 1 {
                        out.push(Value::Int(i as i64));
                    }
                }
                Some(out)
            }
        }
    }

    pub fn call_module(
        &mut self,
        module: &str,
        method: &str,
        args: Vec<Value>,
        span: Span,
    ) -> MlgResult<Value> {
        match (module, method) {
            ("Set", "new") | ("Collections", "set") => {
                let mut keys = HashSet::new();
                let mut items = Vec::new();
                if let Some(arr) = args.first() {
                    if let Value::Array(rc) = arr {
                        for it in rc.borrow().iter() {
                            let k = value_key(it);
                            if keys.insert(k) {
                                items.push(it.clone());
                            }
                        }
                    }
                }
                Ok(self.alloc_store("set", CollectionStore::Set { keys, items }))
            }
            ("Stack", "new") | ("Collections", "stack") => {
                Ok(self.alloc_store("stack", CollectionStore::Stack(Vec::new())))
            }
            ("Queue", "new") | ("Collections", "queue") => {
                Ok(self.alloc_store("queue", CollectionStore::Queue(VecDeque::new())))
            }
            ("Deque", "new") | ("Collections", "deque") => {
                Ok(self.alloc_store("deque", CollectionStore::Deque(VecDeque::new())))
            }
            ("Heap", "new") | ("Heap", "min") | ("Collections", "heap") => {
                let is_min = match method {
                    "min" => true,
                    _ => match args.first() {
                        Some(Value::String(s)) => s != "max",
                        Some(Value::Bool(b)) => *b,
                        _ => true,
                    },
                };
                Ok(self.alloc_store(
                    "heap",
                    CollectionStore::Heap {
                        is_min,
                        seq: 0,
                        heap: BinaryHeap::new(),
                    },
                ))
            }
            ("Heap", "max") => Ok(self.alloc_store(
                "heap",
                CollectionStore::Heap {
                    is_min: false,
                    seq: 0,
                    heap: BinaryHeap::new(),
                },
            )),
            ("SortedMap", "new") | ("Collections", "sorted_map") => {
                Ok(self.alloc_store("sorted_map", CollectionStore::SortedMap(BTreeMap::new())))
            }
            ("LinkedList", "new") | ("Collections", "linked_list") => {
                Ok(self.alloc_store("linked_list", CollectionStore::LinkedList(LinkedList::new())))
            }
            ("Bitset", "new") | ("Collections", "bitset") => {
                let nbits = if let Some(a) = args.first() {
                    a.as_i64(span)?.max(1) as usize
                } else {
                    64
                };
                let words = nbits.div_ceil(64);
                Ok(self.alloc_store(
                    "bitset",
                    CollectionStore::Bitset {
                        bits: vec![0u64; words],
                        nbits,
                    },
                ))
            }
            _ => Err(Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Неизвестный метод коллекции '{}->>{}'", module, method),
                span,
            )),
        }
    }

    pub fn call_instance(
        &mut self,
        kind: &str,
        id: u64,
        method: &str,
        args: Vec<Value>,
        span: Span,
    ) -> MlgResult<Value> {
        if method == "to_array" {
            let items = self.to_vec(id).ok_or_else(|| {
                Diagnostic::error(
                    ErrorKind::RuntimeError,
                    format!("Коллекция #{} не найдена", id),
                    span,
                )
            })?;
            return Ok(Value::Array(Rc::new(RefCell::new(items))));
        }

        // Бинарные операции над двумя set или bitset требуют раздельного чтения
        if kind == "set" && matches!(method, "union" | "intersect" | "diff") {
            let other_id = match args.first() {
                Some(Value::CollectionHandle { kind: k, id: oid }) if k == "set" => *oid,
                _ => {
                    return Err(Diagnostic::error(
                        ErrorKind::TypeError,
                        format!("set->>{}(other) требует другой экземпляр set", method),
                        span,
                    ));
                }
            };
            let a_items = match self.stores.get(&id) {
                Some(CollectionStore::Set { items, .. }) => items.clone(),
                _ => Vec::new(),
            };
            let (b_keys, b_items) = match self.stores.get(&other_id) {
                Some(CollectionStore::Set { keys, items }) => (keys.clone(), items.clone()),
                _ => (HashSet::new(), Vec::new()),
            };
            let mut res_keys = HashSet::new();
            let mut res_items = Vec::new();
            match method {
                "union" => {
                    for v in a_items.into_iter().chain(b_items.into_iter()) {
                        if res_keys.insert(value_key(&v)) {
                            res_items.push(v);
                        }
                    }
                }
                "intersect" => {
                    for v in a_items {
                        let k = value_key(&v);
                        if b_keys.contains(&k) && res_keys.insert(k) {
                            res_items.push(v);
                        }
                    }
                }
                _ => {
                    for v in a_items {
                        let k = value_key(&v);
                        if !b_keys.contains(&k) && res_keys.insert(k) {
                            res_items.push(v);
                        }
                    }
                }
            }
            return Ok(self.alloc_store(
                "set",
                CollectionStore::Set {
                    keys: res_keys,
                    items: res_items,
                },
            ));
        }

        let Some(store) = self.stores.get_mut(&id) else {
            return Err(Diagnostic::error(
                ErrorKind::RuntimeError,
                format!("Недействительный дескриптор коллекции '{}#{}'", kind, id),
                span,
            ));
        };

        match store {
            CollectionStore::Set { keys, items } => match method {
                "insert" | "add" | "push" => {
                    let v = args.into_iter().next().ok_or_else(|| {
                        Diagnostic::error(ErrorKind::TypeError, "set->>add требует элемент", span)
                    })?;
                    let k = value_key(&v);
                    let added = keys.insert(k);
                    if added {
                        items.push(v);
                    }
                    Ok(Value::Bool(added))
                }
                "remove" => {
                    let v = args.first().ok_or_else(|| {
                        Diagnostic::error(ErrorKind::TypeError, "set->>remove требует элемент", span)
                    })?;
                    let k = value_key(v);
                    let existed = keys.remove(&k);
                    if existed {
                        items.retain(|x| value_key(x) != k);
                    }
                    Ok(Value::Bool(existed))
                }
                "contains" | "has" => {
                    let v = args.first().ok_or_else(|| {
                        Diagnostic::error(ErrorKind::TypeError, "set->>contains требует элемент", span)
                    })?;
                    Ok(Value::Bool(keys.contains(&value_key(v))))
                }
                "len" => Ok(Value::Int(items.len() as i64)),
                "is_empty" => Ok(Value::Bool(items.is_empty())),
                "clear" => {
                    keys.clear();
                    items.clear();
                    Ok(Value::Void)
                }
                _ => Err(Diagnostic::error(
                    ErrorKind::RuntimeError,
                    format!("Неизвестный метод set->>{}", method),
                    span,
                )),
            },
            CollectionStore::Stack(vec) => match method {
                "push" => {
                    let v = args.into_iter().next().ok_or_else(|| {
                        Diagnostic::error(ErrorKind::TypeError, "stack->>push требует значение", span)
                    })?;
                    vec.push(v);
                    Ok(Value::Void)
                }
                "pop" => Ok(Value::OptionVal(vec.pop().map(Box::new))),
                "peek" => Ok(Value::OptionVal(vec.last().cloned().map(Box::new))),
                "len" => Ok(Value::Int(vec.len() as i64)),
                "is_empty" => Ok(Value::Bool(vec.is_empty())),
                "clear" => {
                    vec.clear();
                    Ok(Value::Void)
                }
                _ => Err(Diagnostic::error(
                    ErrorKind::RuntimeError,
                    format!("Неизвестный метод stack->>{}", method),
                    span,
                )),
            },
            CollectionStore::Queue(q) => match method {
                "enqueue" | "push" => {
                    let v = args.into_iter().next().ok_or_else(|| {
                        Diagnostic::error(ErrorKind::TypeError, "queue->>enqueue требует значение", span)
                    })?;
                    q.push_back(v);
                    Ok(Value::Void)
                }
                "dequeue" | "pop" => Ok(Value::OptionVal(q.pop_front().map(Box::new))),
                "peek" => Ok(Value::OptionVal(q.front().cloned().map(Box::new))),
                "len" => Ok(Value::Int(q.len() as i64)),
                "is_empty" => Ok(Value::Bool(q.is_empty())),
                "clear" => {
                    q.clear();
                    Ok(Value::Void)
                }
                _ => Err(Diagnostic::error(
                    ErrorKind::RuntimeError,
                    format!("Неизвестный метод queue->>{}", method),
                    span,
                )),
            },
            CollectionStore::Deque(dq) => match method {
                "push_front" => {
                    let v = args.into_iter().next().ok_or_else(|| {
                        Diagnostic::error(ErrorKind::TypeError, "deque->>push_front требует значение", span)
                    })?;
                    dq.push_front(v);
                    Ok(Value::Void)
                }
                "push_back" | "push" => {
                    let v = args.into_iter().next().ok_or_else(|| {
                        Diagnostic::error(ErrorKind::TypeError, "deque->>push_back требует значение", span)
                    })?;
                    dq.push_back(v);
                    Ok(Value::Void)
                }
                "pop_front" => Ok(Value::OptionVal(dq.pop_front().map(Box::new))),
                "pop_back" | "pop" => Ok(Value::OptionVal(dq.pop_back().map(Box::new))),
                "front" | "peek_front" => Ok(Value::OptionVal(dq.front().cloned().map(Box::new))),
                "back" | "peek_back" => Ok(Value::OptionVal(dq.back().cloned().map(Box::new))),
                "len" => Ok(Value::Int(dq.len() as i64)),
                "is_empty" => Ok(Value::Bool(dq.is_empty())),
                "clear" => {
                    dq.clear();
                    Ok(Value::Void)
                }
                _ => Err(Diagnostic::error(
                    ErrorKind::RuntimeError,
                    format!("Неизвестный метод deque->>{}", method),
                    span,
                )),
            },
            CollectionStore::Heap { is_min, seq, heap } => match method {
                "push" => {
                    let v = args.into_iter().next().ok_or_else(|| {
                        Diagnostic::error(ErrorKind::TypeError, "heap->>push требует значение", span)
                    })?;
                    let score = v.as_f64(span).unwrap_or(0.0);
                    *seq = seq.saturating_add(1);
                    heap.push(HeapEntry {
                        score,
                        seq: *seq,
                        val: v,
                        is_min: *is_min,
                    });
                    Ok(Value::Void)
                }
                "pop" => Ok(Value::OptionVal(heap.pop().map(|e| Box::new(e.val)))),
                "peek" => Ok(Value::OptionVal(heap.peek().map(|e| Box::new(e.val.clone())))),
                "len" => Ok(Value::Int(heap.len() as i64)),
                "is_empty" => Ok(Value::Bool(heap.is_empty())),
                "clear" => {
                    heap.clear();
                    Ok(Value::Void)
                }
                _ => Err(Diagnostic::error(
                    ErrorKind::RuntimeError,
                    format!("Неизвестный метод heap->>{}", method),
                    span,
                )),
            },
            CollectionStore::SortedMap(map) => match method {
                "set" | "insert" => {
                    if args.len() != 2 {
                        return Err(Diagnostic::error(
                            ErrorKind::TypeError,
                            "sorted_map->>set(key, val) ожидает 2 аргумента",
                            span,
                        ));
                    }
                    let key = args[0].to_string();
                    map.insert(key, args[1].clone());
                    Ok(Value::Void)
                }
                "get" => {
                    let key = args.first().map(|v| v.to_string()).unwrap_or_default();
                    Ok(Value::OptionVal(map.get(&key).cloned().map(Box::new)))
                }
                "remove" => {
                    let key = args.first().map(|v| v.to_string()).unwrap_or_default();
                    Ok(Value::OptionVal(map.remove(&key).map(Box::new)))
                }
                "has" | "contains" => {
                    let key = args.first().map(|v| v.to_string()).unwrap_or_default();
                    Ok(Value::Bool(map.contains_key(&key)))
                }
                "keys" => Ok(Value::Array(Rc::new(RefCell::new(
                    map.keys().map(|k| Value::String(k.clone())).collect(),
                )))),
                "values" => Ok(Value::Array(Rc::new(RefCell::new(
                    map.values().cloned().collect(),
                )))),
                "min_key" => Ok(Value::OptionVal(
                    map.keys().next().map(|k| Box::new(Value::String(k.clone()))),
                )),
                "max_key" => Ok(Value::OptionVal(
                    map.keys()
                        .next_back()
                        .map(|k| Box::new(Value::String(k.clone()))),
                )),
                "len" => Ok(Value::Int(map.len() as i64)),
                "clear" => {
                    map.clear();
                    Ok(Value::Void)
                }
                _ => Err(Diagnostic::error(
                    ErrorKind::RuntimeError,
                    format!("Неизвестный метод sorted_map->>{}", method),
                    span,
                )),
            },
            CollectionStore::LinkedList(ll) => match method {
                "push_front" => {
                    let v = args.into_iter().next().ok_or_else(|| {
                        Diagnostic::error(ErrorKind::TypeError, "linked_list->>push_front требует значение", span)
                    })?;
                    ll.push_front(v);
                    Ok(Value::Void)
                }
                "push_back" | "push" => {
                    let v = args.into_iter().next().ok_or_else(|| {
                        Diagnostic::error(ErrorKind::TypeError, "linked_list->>push_back требует значение", span)
                    })?;
                    ll.push_back(v);
                    Ok(Value::Void)
                }
                "pop_front" => Ok(Value::OptionVal(ll.pop_front().map(Box::new))),
                "pop_back" | "pop" => Ok(Value::OptionVal(ll.pop_back().map(Box::new))),
                "len" => Ok(Value::Int(ll.len() as i64)),
                "is_empty" => Ok(Value::Bool(ll.is_empty())),
                "clear" => {
                    ll.clear();
                    Ok(Value::Void)
                }
                _ => Err(Diagnostic::error(
                    ErrorKind::RuntimeError,
                    format!("Неизвестный метод linked_list->>{}", method),
                    span,
                )),
            },
            CollectionStore::Bitset { bits, nbits } => match method {
                "set" => {
                    let idx = args.first().ok_or_else(|| {
                        Diagnostic::error(ErrorKind::TypeError, "bitset->>set(idx) требует индекс", span)
                    })?.as_i64(span)?;
                    if idx < 0 {
                        return Err(Diagnostic::error(ErrorKind::TypeError, "Индекс bitset < 0", span));
                    }
                    let u = idx as usize;
                    if u >= *nbits {
                        *nbits = u + 1;
                        bits.resize(nbits.div_ceil(64), 0);
                    }
                    bits[u / 64] |= 1u64 << (u % 64);
                    Ok(Value::Void)
                }
                "unset" | "clear_bit" => {
                    let idx = args.first().ok_or_else(|| {
                        Diagnostic::error(ErrorKind::TypeError, "bitset->>unset(idx) требует индекс", span)
                    })?.as_i64(span)?;
                    if idx >= 0 {
                        let u = idx as usize;
                        if u < *nbits {
                            bits[u / 64] &= !(1u64 << (u % 64));
                        }
                    }
                    Ok(Value::Void)
                }
                "get" | "test" => {
                    let idx = args.first().ok_or_else(|| {
                        Diagnostic::error(ErrorKind::TypeError, "bitset->>test(idx) требует индекс", span)
                    })?.as_i64(span)?;
                    if idx < 0 || (idx as usize) >= *nbits {
                        return Ok(Value::Bool(false));
                    }
                    let u = idx as usize;
                    Ok(Value::Bool(((bits[u / 64] >> (u % 64)) & 1) == 1))
                }
                "count_ones" | "popcount" => {
                    let c: u32 = bits.iter().map(|w| w.count_ones()).sum();
                    Ok(Value::Int(c as i64))
                }
                "len" => Ok(Value::Int(*nbits as i64)),
                "clear" => {
                    bits.fill(0);
                    Ok(Value::Void)
                }
                _ => Err(Diagnostic::error(
                    ErrorKind::RuntimeError,
                    format!("Неизвестный метод bitset->>{}", method),
                    span,
                )),
            },
        }
    }
}
