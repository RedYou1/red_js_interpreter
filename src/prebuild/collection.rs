use crate::prebuild::prelude::*;

const SET_VALUES: &str = "__red_set_values__";
const WEAK_MAP_VALUES: &str = "__red_weak_map_values__";

fn value(js_value: JsValue) -> Rc<RefCell<JsValue>> {
    Rc::new(RefCell::new(js_value))
}

fn object(value: &Rc<RefCell<JsValue>>) -> Option<Rc<RefCell<Prototype>>> {
    match &*value.borrow() {
        JsValue::Prototype(object) => Some(object.clone()),
        _ => None,
    }
}

fn array_values(array: &Rc<RefCell<Prototype>>) -> Vec<Rc<RefCell<JsValue>>> {
    let length = Prototype::find(array.clone(), &"length".into()).1;
    let JsValue::BigInt(length) = inline_borrow!(length) else {
        return Vec::new();
    };
    (0..length.max(0))
        .map(|index| Prototype::find(array.clone(), &JsValue::BigInt(index)).1)
        .collect()
}

fn iterable_values(
    environment: &Environment,
    iterable: &Rc<RefCell<JsValue>>,
) -> Result<Vec<Rc<RefCell<JsValue>>>, &'static str> {
    match inline_borrow!(iterable.clone()) {
        JsValue::Null | JsValue::Undefined => Ok(Vec::new()),
        JsValue::String(string) => Ok(string
            .chars()
            .map(|character| value(JsValue::String(character.to_string())))
            .collect()),
        JsValue::Prototype(iterable) => {
            let length = Prototype::opt_find(iterable.clone(), &"length".into());
            if let Some((_, length)) = length {
                let JsValue::BigInt(length) = inline_borrow!(length) else {
                    return Err("collection initializer has invalid length");
                };
                return Ok((0..length.max(0))
                    .map(|index| Prototype::find(iterable.clone(), &JsValue::BigInt(index)).1)
                    .collect());
            }
            let symbol = Prototype::find(environment.mem.clone(), &"Symbol".into())
                .1
                .borrow()
                .unwrap_proto("collection initializer Symbol");
            let iterator_key = inline_borrow!(Prototype::find(symbol, &"iterator".into()).1);
            if let JsValue::Symbol(_, _) = iterator_key
                && Prototype::opt_find(iterable, &iterator_key).is_some()
            {
                return Err("collection initializer iterators are unsupported");
            }
            Err("collection initializer is not iterable")
        }
        _ => Err("collection initializer is not iterable"),
    }
}

fn same_value_zero(left: &JsValue, right: &JsValue) -> bool {
    match (left, right) {
        (JsValue::Prototype(left), JsValue::Prototype(right)) => Rc::ptr_eq(left, right),
        (JsValue::Number(left), JsValue::Number(right)) => {
            left == right || (left.is_nan() && right.is_nan())
        }
        _ => left == right,
    }
}

fn set_storage(
    this: &Rc<RefCell<JsValue>>,
) -> Option<(Rc<RefCell<Prototype>>, Rc<RefCell<Prototype>>)> {
    let instance = object(this)?;
    let storage = object(&Prototype::find(instance.clone(), &SET_VALUES.into()).1)?;
    Some((instance, storage))
}

fn set_insert(this: &Rc<RefCell<JsValue>>, item: Rc<RefCell<JsValue>>) {
    let Some((instance, storage)) = set_storage(this) else {
        return;
    };
    let values = array_values(&storage);
    if values.iter().any(|existing| {
        same_value_zero(
            &inline_borrow!(existing.clone()),
            &inline_borrow!(item.clone()),
        )
    }) {
        return;
    }
    let index = values.len();
    storage
        .borrow_mut()
        .properties
        .insert(JsValue::BigInt(index as i64), item);
    storage
        .borrow_mut()
        .properties
        .insert("length".into(), value(JsValue::BigInt(index as i64 + 1)));
    instance
        .borrow_mut()
        .properties
        .insert("size".into(), value(JsValue::BigInt(index as i64 + 1)));
}

fn weak_map_storage(this: &Rc<RefCell<JsValue>>) -> Option<Rc<RefCell<Prototype>>> {
    let instance = object(this)?;
    object(&Prototype::find(instance, &WEAK_MAP_VALUES.into()).1)
}

fn weak_key_id(key: &Rc<RefCell<JsValue>>) -> Option<i64> {
    object(key).map(|object| Rc::as_ptr(&object) as usize as i64)
}

fn weak_map_set(
    this: &Rc<RefCell<JsValue>>,
    key: &Rc<RefCell<JsValue>>,
    item: Rc<RefCell<JsValue>>,
) -> Result<(), &'static str> {
    let id = weak_key_id(key).ok_or("WeakMap key must be an object")?;
    let storage = weak_map_storage(this).ok_or("WeakMap receiver is invalid")?;
    storage
        .borrow_mut()
        .properties
        .insert(JsValue::BigInt(id), item);
    Ok(())
}

pub fn prebuild_collections(environment: Environment) {
    new_class!(
        prebuild_set,
        Set,
        Object,;
        constructor, fn_direct, |environment, this, arguments| {
            let Some(instance) = object(&this) else {
                return CodeResult::Error(value(JsValue::String("Set receiver is invalid".to_owned())));
            };
            let storage = new_array(
                array_prototype(&environment),
                Vec::new(),
                environment.logger.clone(),
            );
            instance.borrow_mut().properties.insert(SET_VALUES.into(), storage);
            instance
                .borrow_mut()
                .properties
                .insert("size".into(), value(JsValue::BigInt(0)));
            if let Some(iterable) = arguments.first()
                && let Ok(items) = iterable_values(&environment, iterable)
            {
                for item in items {
                    set_insert(&this, item);
                }
            }
            CodeResult::Return(value(JsValue::Undefined))
        },
        add, fn, |_, this, [item]| {
            set_insert(&this, item);
            CodeResult::Return(this)
        },
        has, fn, |_, this, [item]| {
            let exists = set_storage(&this).is_some_and(|(_, storage)| {
                array_values(&storage).iter().any(|existing| {
                    same_value_zero(&inline_borrow!(existing.clone()), &inline_borrow!(item.clone()))
                })
            });
            CodeResult::Return(value(JsValue::Boolean(exists)))
        },
        delete, fn, |_, this, [item]| {
            let Some((instance, storage)) = set_storage(&this) else {
                return CodeResult::Return(value(JsValue::Boolean(false)));
            };
            let mut items = array_values(&storage);
            let index = items.iter().position(|existing| {
                same_value_zero(&inline_borrow!(existing.clone()), &inline_borrow!(item.clone()))
            });
            let Some(index) = index else {
                return CodeResult::Return(value(JsValue::Boolean(false)));
            };
            items.remove(index);
            replace_array(&storage, &items);
            instance
                .borrow_mut()
                .properties
                .insert("size".into(), value(JsValue::BigInt(items.len() as i64)));
            CodeResult::Return(value(JsValue::Boolean(true)))
        },
        clear, fn, |_, this, []| {
            let Some((instance, storage)) = set_storage(&this) else {
                return CodeResult::Return(value(JsValue::Undefined));
            };
            replace_array(&storage, &[]);
            instance
                .borrow_mut()
                .properties
                .insert("size".into(), value(JsValue::BigInt(0)));
            CodeResult::Return(value(JsValue::Undefined))
        },
        values, fn, |environment, this, []| {
            let Some((_, storage)) = set_storage(&this) else {
                return CodeResult::Return(value(JsValue::Undefined));
            };
            CodeResult::Return(new_array(
                array_prototype(&environment),
                array_values(&storage),
                environment.logger,
            ))
        },
        keys, fn, |environment, this, []| {
            let Some((_, storage)) = set_storage(&this) else {
                return CodeResult::Return(value(JsValue::Undefined));
            };
            CodeResult::Return(new_array(
                array_prototype(&environment),
                array_values(&storage),
                environment.logger,
            ))
        },
        entries, fn, |environment, this, []| {
            let Some((_, storage)) = set_storage(&this) else {
                return CodeResult::Return(value(JsValue::Undefined));
            };
            let entries = array_values(&storage)
                .into_iter()
                .map(|item| new_array(array_prototype(&environment), vec![item.clone(), item], environment.logger.clone()))
                .collect();
            CodeResult::Return(new_array(array_prototype(&environment), entries, environment.logger))
        }
        ;
        Symbol.iterator, fn, |environment, this, []| {
            let Some((_, storage)) = set_storage(&this) else {
                return CodeResult::Return(value(JsValue::Undefined));
            };
            let iterator_symbol = Prototype::find(environment.mem.clone(), &"Symbol".into())
                .1
                .borrow()
                .unwrap_proto("Set iterator Symbol");
            let key = inline_borrow!(Prototype::find(iterator_symbol, &"iterator".into()).1);
            let iterator = Prototype::find(storage.clone(), &key).1;
            let Some(iterator) = Prototype::callable_object(&iterator) else {
                return CodeResult::Return(value(JsValue::Undefined));
            };
            run_function_object(
                iterator,
                value(JsValue::Prototype(storage)),
                Vec::new(),
                environment.logger.clone(),
            )
        }
    );

    new_class!(
        prebuild_weak_map,
        WeakMap,
        Object,;
        constructor, fn, |environment, this, [iterable]| {
            let Some(instance) = object(&this) else {
                return CodeResult::Error(value(JsValue::String("WeakMap receiver is invalid".to_owned())));
            };
            let storage = Prototype::new_child(object_prototype(&environment), None, []);
            instance
                .borrow_mut()
                .properties
                .insert(WEAK_MAP_VALUES.into(), value(JsValue::Prototype(storage)));
            if let Ok(entries) = iterable_values(&environment, &iterable) {
                for entry in entries {
                    let Some(entry) = object(&entry) else {
                        return CodeResult::Error(value(JsValue::String("WeakMap initializer entry must be an object".to_owned())));
                    };
                    let pair = array_values(&entry);
                    let (Some(key), Some(item)) = (pair.first(), pair.get(1)) else {
                        return CodeResult::Error(value(JsValue::String("WeakMap initializer entry must contain a key and value".to_owned())));
                    };
                    if let Err(message) = weak_map_set(&this, key, item.clone()) {
                        return CodeResult::Error(value(JsValue::String(message.to_owned())));
                    }
                }
            }
            CodeResult::Return(value(JsValue::Undefined))
        },
        set, fn, |_, this, [key, item]| {
            match weak_map_set(&this, &key, item) {
                Ok(()) => CodeResult::Return(this),
                Err(message) => CodeResult::Error(value(JsValue::String(message.to_owned()))),
            }
        },
        get, fn, |_, this, [key]| {
            let result = weak_key_id(&key)
                .and_then(|id| weak_map_storage(&this).and_then(|storage| {
                    storage.borrow().properties.get(&JsValue::BigInt(id)).cloned()
                }))
                .unwrap_or_else(|| value(JsValue::Undefined));
            CodeResult::Return(result)
        },
        has, fn, |_, this, [key]| {
            let exists = weak_key_id(&key).is_some_and(|id| {
                weak_map_storage(&this)
                    .is_some_and(|storage| storage.borrow().properties.contains_key(&JsValue::BigInt(id)))
            });
            CodeResult::Return(value(JsValue::Boolean(exists)))
        },
        delete, fn, |_, this, [key]| {
            let removed = weak_key_id(&key).is_some_and(|id| {
                weak_map_storage(&this).is_some_and(|storage| {
                    storage.borrow_mut().properties.remove(&JsValue::BigInt(id)).is_some()
                })
            });
            CodeResult::Return(value(JsValue::Boolean(removed)))
        };
    );
    prebuild_set(environment.clone());
    prebuild_weak_map(environment);
}

fn object_prototype(environment: &Environment) -> Rc<RefCell<Prototype>> {
    Prototype::find(environment.mem.clone(), &"Object".into())
        .1
        .borrow()
        .unwrap_proto("collection Object prototype")
}

fn array_prototype(environment: &Environment) -> Rc<RefCell<Prototype>> {
    Prototype::find(environment.mem.clone(), &"Array".into())
        .1
        .borrow()
        .unwrap_proto("collection Array prototype")
}

fn replace_array(array: &Rc<RefCell<Prototype>>, values: &[Rc<RefCell<JsValue>>]) {
    let mut array = array.borrow_mut();
    array
        .properties
        .retain(|key, _| !matches!(key, JsValue::BigInt(index) if *index >= 0));
    for (index, item) in values.iter().enumerate() {
        array
            .properties
            .insert(JsValue::BigInt(index as i64), item.clone());
    }
    array
        .properties
        .insert("length".into(), value(JsValue::BigInt(values.len() as i64)));
}
