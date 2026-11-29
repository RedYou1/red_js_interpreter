use crate::prebuild::prelude::*;

const ENTRIES: &str = "__red_url_search_params_entries__";

fn value(js_value: JsValue) -> Rc<RefCell<JsValue>> {
    Rc::new(RefCell::new(js_value))
}

fn object(value: &Rc<RefCell<JsValue>>) -> Option<Rc<RefCell<Prototype>>> {
    match &*value.borrow() {
        JsValue::Prototype(object) => Some(object.clone()),
        _ => None,
    }
}

fn array_prototype(environment: &Environment) -> Rc<RefCell<Prototype>> {
    Prototype::find(environment.mem.clone(), &"Array".into())
        .1
        .borrow()
        .unwrap_proto("URLSearchParams Array prototype")
}

fn stringify(value: &Rc<RefCell<JsValue>>) -> String {
    inline_borrow!(value.clone()).print()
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

fn parse_initializer(
    initializer: Option<&Rc<RefCell<JsValue>>>,
) -> Result<Vec<(String, String)>, &'static str> {
    let Some(initializer) = initializer else {
        return Ok(Vec::new());
    };
    match inline_borrow!(initializer.clone()) {
        JsValue::Undefined | JsValue::Null => Ok(Vec::new()),
        JsValue::String(query) => {
            let query = query.strip_prefix('?').unwrap_or(&query);
            Ok(form_urlencoded::parse(query.as_bytes())
                .map(|(key, value)| (key.into_owned(), value.into_owned()))
                .collect())
        }
        JsValue::Prototype(source) => {
            if let Some((_, length)) = Prototype::opt_find(source.clone(), &"length".into()) {
                let JsValue::BigInt(length) = inline_borrow!(length) else {
                    return Err("URLSearchParams initializer has invalid length");
                };
                let mut entries = Vec::new();
                for index in 0..length.max(0) {
                    let pair = Prototype::find(source.clone(), &JsValue::BigInt(index)).1;
                    let Some(pair) = object(&pair) else {
                        return Err("URLSearchParams sequence entries must be pairs");
                    };
                    let pair = array_values(&pair);
                    if pair.len() != 2 {
                        return Err("URLSearchParams sequence entries must contain two items");
                    }
                    entries.push((stringify(&pair[0]), stringify(&pair[1])));
                }
                return Ok(entries);
            }
            let source = source.borrow();
            let mut entries = source
                .properties
                .iter()
                .filter_map(|(key, item)| match key {
                    JsValue::String(key)
                        if key != "__proto__"
                            && !source
                                .non_enumerable
                                .contains(&JsValue::String(key.clone())) =>
                    {
                        Some((key.clone(), stringify(item)))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            entries.sort_by(|left, right| left.0.cmp(&right.0));
            Ok(entries)
        }
        _ => Err("URLSearchParams initializer must be a string, object, or pair sequence"),
    }
}

fn read_entries(
    this: &Rc<RefCell<JsValue>>,
) -> Option<(Rc<RefCell<Prototype>>, Vec<(String, String)>)> {
    let instance = object(this)?;
    let entries = object(&Prototype::find(instance.clone(), &ENTRIES.into()).1)?;
    let entries = array_values(&entries)
        .into_iter()
        .filter_map(|pair| {
            let pair = object(&pair)?;
            let pair = array_values(&pair);
            (pair.len() == 2).then(|| (stringify(&pair[0]), stringify(&pair[1])))
        })
        .collect();
    Some((instance, entries))
}

fn write_entries(
    environment: &Environment,
    this: &Rc<RefCell<JsValue>>,
    entries: &[(String, String)],
) {
    let Some(instance) = object(this) else {
        return;
    };
    let length = entries.len();
    let array_prototype = array_prototype(environment);
    let pairs = entries
        .iter()
        .map(|(key, item)| {
            new_array(
                array_prototype.clone(),
                vec![
                    value(JsValue::String(key.clone())),
                    value(JsValue::String(item.clone())),
                ],
                environment.logger.clone(),
            )
        })
        .collect();
    let entries = new_array(array_prototype, pairs, environment.logger.clone());
    instance
        .borrow_mut()
        .properties
        .insert(ENTRIES.into(), entries);
    instance
        .borrow_mut()
        .properties
        .insert("size".into(), value(JsValue::BigInt(length as i64)));
}

fn query_string(entries: &[(String, String)]) -> String {
    let mut serializer = form_urlencoded::Serializer::new(String::new());
    for (key, item) in entries {
        serializer.append_pair(key, item);
    }
    serializer.finish()
}

new_class!(
    prebuild_url_search_params,
    URLSearchParams,
    Object,;
    constructor, fn_direct, |environment, this, arguments| {
        let entries = match parse_initializer(arguments.first()) {
            Ok(entries) => entries,
            Err(message) => return CodeResult::Error(value(JsValue::String(message.to_owned()))),
        };
        write_entries(&environment, &this, &entries);
        CodeResult::Return(value(JsValue::Undefined))
    },
    append, fn, |environment, this, [key, item]| {
        let Some((_, mut entries)) = read_entries(&this) else {
            return CodeResult::Error(value(JsValue::String("URLSearchParams receiver is invalid".to_owned())));
        };
        entries.push((stringify(&key), stringify(&item)));
        write_entries(&environment, &this, &entries);
        CodeResult::Return(this)
    },
    delete, fn, |environment, this, [key, item_value]| {
        let Some((_, mut entries)) = read_entries(&this) else {
            return CodeResult::Error(value(JsValue::String("URLSearchParams receiver is invalid".to_owned())));
        };
        let key = stringify(&key);
        let item_value = (!matches!(inline_borrow!(item_value.clone()), JsValue::Undefined))
            .then(|| stringify(&item_value));
        entries.retain(|(entry_key, entry_value)| {
            entry_key != &key || item_value.as_ref().is_some_and(|value| entry_value != value)
        });
        write_entries(&environment, &this, &entries);
        CodeResult::Return(value(JsValue::Undefined))
    },
    get, fn, |_, this, [key]| {
        let key = stringify(&key);
        let result = read_entries(&this)
            .and_then(|(_, entries)| entries.into_iter().find(|(entry_key, _)| entry_key == &key))
            .map_or(JsValue::Null, |(_, item)| JsValue::String(item));
        CodeResult::Return(value(result))
    },
    getAll, fn, |environment, this, [key]| {
        let key = stringify(&key);
        let values = read_entries(&this)
            .map(|(_, entries)| {
                entries
                    .into_iter()
                    .filter(|(entry_key, _)| entry_key == &key)
                    .map(|(_, item)| value(JsValue::String(item)))
                    .collect()
            })
            .unwrap_or_default();
        CodeResult::Return(new_array(array_prototype(&environment), values, environment.logger))
    },
    has, fn, |_, this, [key, item_value]| {
        let key = stringify(&key);
        let item_value = (!matches!(inline_borrow!(item_value.clone()), JsValue::Undefined))
            .then(|| stringify(&item_value));
        let exists = read_entries(&this).is_some_and(|(_, entries)| {
            entries.iter().any(|(entry_key, entry_value)| {
                entry_key == &key
                    && item_value.as_ref().is_none_or(|value| entry_value == value)
            })
        });
        CodeResult::Return(value(JsValue::Boolean(exists)))
    },
    set, fn, |environment, this, [key, item]| {
        let Some((_, entries)) = read_entries(&this) else {
            return CodeResult::Error(value(JsValue::String("URLSearchParams receiver is invalid".to_owned())));
        };
        let key = stringify(&key);
        let item = stringify(&item);
        let mut updated = Vec::new();
        let mut replaced = false;
        for (entry_key, entry_value) in entries {
            if entry_key == key {
                if !replaced {
                    updated.push((key.clone(), item.clone()));
                    replaced = true;
                }
            } else {
                updated.push((entry_key, entry_value));
            }
        }
        if !replaced {
            updated.push((key, item));
        }
        write_entries(&environment, &this, &updated);
        CodeResult::Return(this)
    },
    toString, fn, |_, this, []| {
        let query = read_entries(&this).map_or_else(String::new, |(_, entries)| query_string(&entries));
        CodeResult::Return(value(JsValue::String(query)))
    },
    values, fn, |environment, this, []| {
        let values = read_entries(&this)
            .map(|(_, entries)| entries.into_iter().map(|(_, item)| value(JsValue::String(item))).collect())
            .unwrap_or_default();
        CodeResult::Return(new_array(array_prototype(&environment), values, environment.logger))
    },
    keys, fn, |environment, this, []| {
        let keys = read_entries(&this)
            .map(|(_, entries)| entries.into_iter().map(|(key, _)| value(JsValue::String(key))).collect())
            .unwrap_or_default();
        CodeResult::Return(new_array(array_prototype(&environment), keys, environment.logger))
    },
    entries, fn, |environment, this, []| {
        let array_prototype = array_prototype(&environment);
        let pairs = read_entries(&this)
            .map(|(_, entries)| entries.into_iter().map(|(key, item)| {
                new_array(array_prototype.clone(), vec![value(JsValue::String(key)), value(JsValue::String(item))], environment.logger.clone())
            }).collect())
            .unwrap_or_default();
        CodeResult::Return(new_array(array_prototype, pairs, environment.logger))
    };
);
