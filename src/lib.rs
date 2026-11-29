#![feature(maybe_uninit_array_assume_init)]

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    fmt::Debug,
    num::NonZero,
    rc::Rc,
};

mod code_manipulation;
mod generator;
mod jsvalue;
mod parser;
mod prebuild;
mod prototype;
mod runnable;
pub use code_manipulation::*;
pub use generator::*;
pub use jsvalue::JsValue;
pub use parser::expr::Expr;
pub use parser::lexer::Token;
pub use parser::parse;
pub use parser::parse_with_extensions;
pub use parser::parser::{CustomCode, CustomExpression, Parser, ParserExtensions};
pub use prebuild::array::new_array;
pub use prebuild::console::default_console_config;
pub use prebuild::promise::{rejected_promise, resolved_promise};
pub use prototype::{PropertyDescriptor, Prototype};
pub use runnable::*;

pub use parser::ast as parser_ast;

#[derive(Debug, PartialEq, PartialOrd, Clone, Copy)]
pub enum LogLevel {
    Trace = 0,
    Info = 1,
    Warning = 2,
    Error = 3,
    Fatal = 4,
}

pub trait Logger {
    fn logln(&mut self, level: LogLevel, message: &dyn Fn() -> String);
    fn logln_str(&mut self, level: LogLevel, message: &str) {
        self.logln(level, &|| message.to_owned());
    }
}

pub trait DataLogger: Logger {
    type LogData;
    fn prepare(&self, level: LogLevel, message: &dyn Fn() -> String) -> Self::LogData;
    fn logln_data(&mut self, data: Self::LogData);
}

impl<T: DataLogger> Logger for T {
    fn logln(&mut self, level: LogLevel, message: &dyn Fn() -> String) {
        self.logln_data(self.prepare(level, message));
    }
}

pub struct StdOutLogger;
impl DataLogger for StdOutLogger {
    type LogData = String;
    fn prepare(&self, level: LogLevel, message: &dyn Fn() -> String) -> Self::LogData {
        format!("{level:?}: {}", message())
    }
    fn logln_data(&mut self, data: Self::LogData) {
        println!("{data}");
    }
}

pub struct FilterLogs<T: DataLogger> {
    logger: T,
    min_level: LogLevel,
}
impl<T: DataLogger> FilterLogs<T> {
    pub const fn new(logger: T, min_level: LogLevel) -> Self {
        Self { logger, min_level }
    }
}
impl<T: DataLogger> DataLogger for FilterLogs<T> {
    type LogData = Option<T::LogData>;
    fn prepare(&self, level: LogLevel, message: &dyn Fn() -> String) -> Self::LogData {
        if level >= self.min_level {
            Some(self.logger.prepare(level, message))
        } else {
            None
        }
    }
    fn logln_data(&mut self, data: Self::LogData) {
        if let Some(data) = data {
            self.logger.logln_data(data);
        }
    }
}

pub struct LastNLogs<T: DataLogger> {
    logger: T,
    logs: VecDeque<T::LogData>,
    max_amount: NonZero<usize>,
}
impl<T: DataLogger> LastNLogs<T> {
    pub const fn new_empty(logger: T, max_amount: NonZero<usize>) -> Self {
        Self {
            logger,
            logs: VecDeque::new(),
            max_amount,
        }
    }
    pub const fn new_custom(
        logger: T,
        max_amount: NonZero<usize>,
        logs: VecDeque<T::LogData>,
    ) -> Self {
        Self {
            logger,
            logs,
            max_amount,
        }
    }
}
impl<T: DataLogger> DataLogger for LastNLogs<T> {
    type LogData = T::LogData;
    fn prepare(&self, level: LogLevel, message: &dyn Fn() -> String) -> Self::LogData {
        self.logger.prepare(level, message)
    }
    fn logln_data(&mut self, data: Self::LogData) {
        if self.logs.len() == self.max_amount.get() {
            self.logs.pop_front();
        }
        self.logs.push_back(data);
    }
}
impl<T: DataLogger> LastNLogs<T> {
    pub fn flush(&mut self) {
        for data in self.logs.drain(..) {
            self.logger.logln_data(data);
        }
    }
}
impl<T: DataLogger> Drop for LastNLogs<T> {
    fn drop(&mut self) {
        self.flush();
    }
}

#[cfg(test)]
mod tests;

use crate::prebuild::{
    array::prebuild_array,
    collection::prebuild_collections,
    console::prebuild_console,
    date::prebuild_date,
    error::{prebuild_error, prebuild_syntax_error, prebuild_type_error, prebuild_uri_error},
    iterator::{prebuild_iterator, prebuild_itergen},
    math::prebuild_math,
    number::prebuild_number,
    prebuild_runnable, prebuild_runnable_direct,
    regex::prebuild_regex,
    string::prebuild_string,
    symbol::{prebuild_symbol, prebuild_symbol_registry},
    uri::prebuild_uri,
    url_search_params::prebuild_url_search_params,
};

#[macro_export]
macro_rules! inline_borrow {
    ($obj:expr) => {{
        let t = $obj;
        Clone::clone(&*t.borrow())
    }};
}

#[derive(Clone)]
pub struct Environment {
    pub mem: Rc<RefCell<Prototype>>,
    pub logger: Rc<RefCell<dyn Logger>>,
}

impl Environment {
    pub fn with_mem(&self, mem: Rc<RefCell<Prototype>>) -> Self {
        Self {
            mem,
            logger: self.logger.clone(),
        }
    }
}

const PROTO_NAME: &str = "__proto__";
const PROTOTYPE_NAME: &str = "prototype";
const CONSTRUCTOR_NAME: &str = "constructor";
pub(crate) const PRIMITIVE_BOX_MARKER: &str = "__red_js_primitive_box__";
pub(crate) const PRIMITIVE_BOX_VALUE: &str = "__red_js_primitive_value__";

fn descriptor_field(
    descriptor: &Rc<RefCell<Prototype>>,
    name: &str,
) -> Option<Rc<RefCell<JsValue>>> {
    descriptor.borrow().properties.get(&name.into()).cloned()
}

fn descriptor_boolean(descriptor: &Rc<RefCell<Prototype>>, name: &str) -> bool {
    Prototype::find(descriptor.clone(), &name.into())
        .1
        .borrow()
        .is_truthy()
}

fn descriptor_error(message: &str) -> CodeResult {
    CodeResult::Error(Rc::new(RefCell::new(JsValue::String(message.to_owned()))))
}

fn descriptor_accessor_value(
    descriptor: &Rc<RefCell<Prototype>>,
    name: &str,
) -> Result<Option<Rc<RefCell<JsValue>>>, &'static str> {
    let Some(value) = descriptor_field(descriptor, name) else {
        return Ok(None);
    };
    if matches!(inline_borrow!(value.clone()), JsValue::Undefined) {
        return Ok(None);
    }
    if Prototype::callable_object(&value).is_some() {
        Ok(Some(value))
    } else {
        Err("accessor must be callable or undefined")
    }
}

fn same_value(left: &Rc<RefCell<JsValue>>, right: &Rc<RefCell<JsValue>>) -> bool {
    let left = inline_borrow!(left.clone());
    let right = inline_borrow!(right.clone());
    match (&left, &right) {
        (JsValue::Prototype(left), JsValue::Prototype(right)) => Rc::ptr_eq(left, right),
        _ => left == right,
    }
}

fn same_optional_value(
    left: Option<&Rc<RefCell<JsValue>>>,
    right: Option<&Rc<RefCell<JsValue>>>,
) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => same_value(left, right),
        _ => false,
    }
}

fn define_property(
    target: Rc<RefCell<Prototype>>,
    key: JsValue,
    descriptor: Rc<RefCell<Prototype>>,
) -> CodeResult {
    let has_getter = descriptor_field(&descriptor, "get").is_some();
    let has_setter = descriptor_field(&descriptor, "set").is_some();
    let has_value = descriptor_field(&descriptor, "value").is_some();
    let has_writable = descriptor_field(&descriptor, "writable").is_some();
    let has_accessor = has_getter || has_setter;
    let has_data = has_value || has_writable;
    if has_accessor && has_data {
        return descriptor_error("descriptor cannot mix data and accessor properties");
    }

    let existing = target.borrow().properties.get(&key).cloned();
    let old_descriptor = target.borrow().property_descriptors.get(&key).cloned();
    let old_accessor = old_descriptor
        .as_ref()
        .is_some_and(|descriptor| descriptor.accessor);
    let accessor = if has_accessor {
        true
    } else if has_data {
        false
    } else {
        old_accessor
    };
    let old_enumerable = existing.is_some() && !target.borrow().non_enumerable.contains(&key);
    let enumerable = if descriptor_field(&descriptor, "enumerable").is_some() {
        descriptor_boolean(&descriptor, "enumerable")
    } else {
        old_enumerable
    };
    let configurable = if descriptor_field(&descriptor, "configurable").is_some() {
        descriptor_boolean(&descriptor, "configurable")
    } else {
        old_descriptor
            .as_ref()
            .map_or(existing.is_some(), |descriptor| descriptor.configurable)
    };
    let writable = if accessor {
        false
    } else if has_writable {
        descriptor_boolean(&descriptor, "writable")
    } else if old_accessor {
        false
    } else {
        old_descriptor
            .as_ref()
            .map_or(existing.is_some(), |descriptor| descriptor.writable)
    };
    let getter = if accessor {
        if has_getter {
            match descriptor_accessor_value(&descriptor, "get") {
                Ok(getter) => getter,
                Err(message) => return descriptor_error(message),
            }
        } else {
            old_descriptor
                .as_ref()
                .filter(|descriptor| descriptor.accessor)
                .and_then(|descriptor| descriptor.getter.clone())
        }
    } else {
        None
    };
    let setter = if accessor {
        if has_setter {
            match descriptor_accessor_value(&descriptor, "set") {
                Ok(setter) => setter,
                Err(message) => return descriptor_error(message),
            }
        } else {
            old_descriptor
                .as_ref()
                .filter(|descriptor| descriptor.accessor)
                .and_then(|descriptor| descriptor.setter.clone())
        }
    } else {
        None
    };
    let property_value = if accessor {
        Rc::new(RefCell::new(JsValue::Undefined))
    } else if has_value {
        descriptor_field(&descriptor, "value").expect("present value descriptor")
    } else if old_accessor {
        Rc::new(RefCell::new(JsValue::Undefined))
    } else {
        existing
            .clone()
            .unwrap_or_else(|| Rc::new(RefCell::new(JsValue::Undefined)))
    };
    let next_descriptor = PropertyDescriptor {
        accessor,
        getter,
        setter,
        writable,
        configurable,
    };

    if let Some(old) = old_descriptor.as_ref().filter(|old| !old.configurable) {
        let changes_accessor = old.accessor != next_descriptor.accessor;
        let changes_getter = has_getter
            && !same_optional_value(old.getter.as_ref(), next_descriptor.getter.as_ref());
        let changes_setter = has_setter
            && !same_optional_value(old.setter.as_ref(), next_descriptor.setter.as_ref());
        let changes_value = has_value
            && existing
                .as_ref()
                .is_some_and(|existing| !same_value(existing, &property_value));
        if configurable
            || enumerable != old_enumerable
            || changes_accessor
            || changes_getter
            || changes_setter
            || (!old.accessor && !old.writable && (writable || changes_value))
        {
            return descriptor_error("cannot redefine a non-configurable property");
        }
    }

    let mut target_properties = target.borrow_mut();
    if enumerable {
        target_properties.non_enumerable.remove(&key);
    } else {
        target_properties.non_enumerable.insert(key.clone());
    }
    target_properties
        .properties
        .insert(key.clone(), property_value);
    target_properties
        .property_descriptors
        .insert(key, next_descriptor);
    drop(target_properties);
    CodeResult::Return(Rc::new(RefCell::new(JsValue::Prototype(target))))
}

fn object_assign(environment: Environment, arguments: Vec<Rc<RefCell<JsValue>>>) -> CodeResult {
    let Some(target) = arguments.first().cloned() else {
        return descriptor_error("Object.assign requires a target");
    };
    let JsValue::Prototype(target_object) = inline_borrow!(target.clone()) else {
        return descriptor_error("Object.assign target must be an object");
    };

    for source in arguments.into_iter().skip(1) {
        let JsValue::Prototype(source_object) = inline_borrow!(source.clone()) else {
            continue;
        };
        let keys = {
            let source = source_object.borrow();
            source
                .properties
                .keys()
                .filter(|key| *key != &PROTO_NAME.into() && !source.non_enumerable.contains(*key))
                .cloned()
                .collect::<Vec<_>>()
        };
        for key in keys {
            let mut property_value = Prototype::find(source_object.clone(), &key).1;
            let descriptor = source_object
                .borrow()
                .property_descriptors
                .get(&key)
                .cloned();
            if let Some(descriptor) = descriptor.filter(|descriptor| descriptor.accessor) {
                property_value = if let Some(getter) = descriptor.getter {
                    let Some(getter) = Prototype::callable_object(&getter) else {
                        return descriptor_error("Object.assign source getter is not callable");
                    };
                    match run_function_object(
                        getter,
                        Rc::new(RefCell::new(JsValue::Prototype(source_object.clone()))),
                        Vec::new(),
                        environment.logger.clone(),
                    ) {
                        CodeResult::Return(value) => value,
                        CodeResult::Error(error) => return CodeResult::Error(error),
                        _ => Rc::new(RefCell::new(JsValue::Undefined)),
                    }
                } else {
                    Rc::new(RefCell::new(JsValue::Undefined))
                };
            }
            match crate::parser::expr::assign_property(
                &environment,
                target_object.clone(),
                Rc::new(RefCell::new(key)),
                property_value,
            ) {
                CodeResult::Error(error) => return CodeResult::Error(error),
                _ => {}
            }
        }
    }
    CodeResult::Return(target)
}

pub fn prebuild_prototypes(
    console_config: impl Fn(Environment) -> Rc<RefCell<Prototype>>,
    logger: Rc<RefCell<dyn Logger>>,
) -> Rc<RefCell<Prototype>> {
    let object = Rc::new(RefCell::new(Prototype {
        name: Some("Object"),
        properties: HashMap::from([(PROTO_NAME.into(), Rc::new(RefCell::new(JsValue::Null)))]),
        property_descriptors: HashMap::new(),
        non_enumerable: std::collections::HashSet::new(),
        formating: false,
    }));

    let function = Prototype::new_child(object.clone(), Some("Function"), []);
    function.borrow_mut().properties.insert(
        PROTOTYPE_NAME.into(),
        Rc::new(RefCell::new(JsValue::Prototype(function.clone()))),
    );

    let env = Environment {
        mem: Rc::new(RefCell::new(Prototype {
            name: None,
            properties: HashMap::from([
                (
                    stringify!(Object).into(),
                    Rc::new(RefCell::new(JsValue::Prototype(object.clone()))),
                ),
                (
                    stringify!(Function).into(),
                    Rc::new(RefCell::new(JsValue::Prototype(function.clone()))),
                ),
            ]),
            property_descriptors: HashMap::new(),
            non_enumerable: std::collections::HashSet::new(),
            formating: false,
        })),
        logger,
    };

    let obj = object.clone();
    object.borrow_mut().properties.insert(
        CONSTRUCTOR_NAME.into(),
        new_runnable_with_object(
            function.clone(),
            object.clone(),
            "Object.constructor",
            prebuild_runnable(
                env.clone(),
                Box::new(move |_mem, _this, [value]| {
                    if let JsValue::Undefined | JsValue::Null = inline_borrow!(value.clone()) {
                        CodeResult::Return(Rc::new(RefCell::new(JsValue::Prototype(
                            Prototype::new_child(
                                obj.clone(),
                                None,
                                [(
                                    PROTOTYPE_NAME.into(),
                                    Rc::new(RefCell::new(JsValue::Prototype(obj.clone()))),
                                )],
                            ),
                        ))))
                    } else if let JsValue::Prototype(_) = inline_borrow!(value.clone()) {
                        CodeResult::Return(value.clone())
                    } else {
                        todo!() // return as an object of primitive wrapper
                    }
                }),
            ),
        ),
    );

    let descriptor_object = object.clone();
    object.borrow_mut().properties.insert(
        "getOwnPropertyDescriptor".into(),
        new_runnable_with_object(
            function.clone(),
            object.clone(),
            "Object.getOwnPropertyDescriptor",
            prebuild_runnable(
                env.clone(),
                Box::new(move |_env, _, [value, key]| {
                    let JsValue::Prototype(target) = inline_borrow!(value) else {
                        return CodeResult::Return(Rc::new(RefCell::new(JsValue::Undefined)));
                    };
                    let key = inline_borrow!(key);
                    let Some(property) = target.borrow().properties.get(&key).cloned() else {
                        return CodeResult::Return(Rc::new(RefCell::new(JsValue::Undefined)));
                    };
                    let metadata = target.borrow().property_descriptors.get(&key).cloned();
                    let enumerable = !target.borrow().non_enumerable.contains(&key);
                    let configurable = metadata.as_ref().map_or(true, |descriptor| descriptor.configurable);
                    let mut descriptor_properties = vec![
                        ("enumerable".into(), Rc::new(RefCell::new(JsValue::Boolean(enumerable)))),
                        ("configurable".into(), Rc::new(RefCell::new(JsValue::Boolean(configurable)))),
                    ];
                    if let Some(metadata) = metadata.as_ref().filter(|descriptor| descriptor.accessor) {
                        descriptor_properties.push((
                            "get".into(),
                            metadata.getter.clone().unwrap_or_else(|| Rc::new(RefCell::new(JsValue::Undefined))),
                        ));
                        descriptor_properties.push((
                            "set".into(),
                            metadata.setter.clone().unwrap_or_else(|| Rc::new(RefCell::new(JsValue::Undefined))),
                        ));
                    } else {
                        let writable = metadata.as_ref().map_or(
                            !matches!(key, JsValue::String(ref key) if key == "name" || key == "length"),
                            |descriptor| descriptor.writable,
                        );
                        descriptor_properties.push(("value".into(), property));
                        descriptor_properties.push((
                            "writable".into(),
                            Rc::new(RefCell::new(JsValue::Boolean(writable))),
                        ));
                    }
                    let descriptor = Prototype::new_child(
                        descriptor_object.clone(),
                        None,
                        descriptor_properties,
                    );
                    descriptor.borrow_mut().properties.remove(&PROTO_NAME.into());
                    CodeResult::Return(Rc::new(RefCell::new(JsValue::Prototype(descriptor))))
                }),
            ),
        ),
    );

    object.borrow_mut().properties.insert(
        "defineProperty".into(),
        new_builtin_runnable_with_object(
            function.clone(),
            object.clone(),
            "Object.defineProperty",
            prebuild_runnable(
                env.clone(),
                Box::new(|_env, _, [target, key, descriptor]| {
                    let JsValue::Prototype(target) = inline_borrow!(target) else {
                        return CodeResult::Error(Rc::new(RefCell::new(JsValue::String(
                            "Object.defineProperty target must be an object".to_owned(),
                        ))));
                    };
                    let JsValue::Prototype(descriptor) = inline_borrow!(descriptor) else {
                        return CodeResult::Error(Rc::new(RefCell::new(JsValue::String(
                            "Object.defineProperty descriptor must be an object".to_owned(),
                        ))));
                    };
                    define_property(target, inline_borrow!(key), descriptor)
                }),
            ),
        ),
    );

    object.borrow_mut().properties.insert(
        "assign".into(),
        new_builtin_runnable_with_object(
            function.clone(),
            object.clone(),
            "Object.assign",
            prebuild_runnable_direct(
                env.clone(),
                Box::new(|environment, _, arguments| object_assign(environment, arguments)),
            ),
        ),
    );

    object.borrow_mut().properties.insert(
        "keys".into(),
        new_runnable_with_object(
            function.clone(),
            object.clone(),
            "Object.keys",
            prebuild_runnable(
                env.clone(),
                Box::new(|env, _, [value]| {
                    let JsValue::Prototype(target) = inline_borrow!(value) else {
                        return CodeResult::Return(Rc::new(RefCell::new(JsValue::Undefined)));
                    };
                    let keys = {
                        let target = target.borrow();
                        target
                            .properties
                            .keys()
                            .filter_map(|key| match key {
                                JsValue::String(key)
                                    if key != PROTO_NAME
                                        && !target.non_enumerable.contains(&key.as_str().into()) =>
                                {
                                    Some(Rc::new(RefCell::new(JsValue::String(key.clone()))))
                                }
                                _ => None,
                            })
                            .collect()
                    };
                    let array = Prototype::find(env.mem.clone(), &stringify!(Array).into())
                        .1
                        .borrow()
                        .unwrap_proto("Object.keys for Array");
                    CodeResult::Return(new_array(array, keys, env.logger))
                }),
            ),
        ),
    );

    object.borrow_mut().properties.insert(
        "getOwnPropertyNames".into(),
        new_runnable_with_object(
            function.clone(),
            object.clone(),
            "Object.getOwnPropertyNames",
            prebuild_runnable(
                env.clone(),
                Box::new(|env, _, [value]| {
                    let JsValue::Prototype(target) = inline_borrow!(value) else {
                        return CodeResult::Return(Rc::new(RefCell::new(JsValue::Undefined)));
                    };
                    let names = target
                        .borrow()
                        .properties
                        .keys()
                        .filter_map(|key| match key {
                            JsValue::String(key) if key != PROTO_NAME => {
                                Some(Rc::new(RefCell::new(JsValue::String(key.clone()))))
                            }
                            _ => None,
                        })
                        .collect();
                    let array = Prototype::find(env.mem.clone(), &stringify!(Array).into())
                        .1
                        .borrow()
                        .unwrap_proto("Object.getOwnPropertyNames for Array");
                    CodeResult::Return(new_array(array, names, env.logger))
                }),
            ),
        ),
    );

    let own_property_object = object.clone();
    object.borrow_mut().properties.insert(
        "hasOwnProperty".into(),
        new_runnable_with_object(
            function.clone(),
            object.clone(),
            "Object.prototype.hasOwnProperty",
            prebuild_runnable(
                env.clone(),
                Box::new(move |_env, this, [key]| {
                    let JsValue::Prototype(target) = inline_borrow!(this) else {
                        return CodeResult::Return(Rc::new(RefCell::new(JsValue::Boolean(false))));
                    };
                    let key = inline_borrow!(key);
                    CodeResult::Return(Rc::new(RefCell::new(JsValue::Boolean(
                        target.borrow().properties.contains_key(&key),
                    ))))
                }),
            ),
        ),
    );

    object.borrow_mut().properties.insert(
        "propertyIsEnumerable".into(),
        new_runnable_with_object(
            function.clone(),
            own_property_object,
            "Object.prototype.propertyIsEnumerable",
            prebuild_runnable(
                env.clone(),
                Box::new(|_env, this, [key]| {
                    let JsValue::Prototype(target) = inline_borrow!(this) else {
                        return CodeResult::Return(Rc::new(RefCell::new(JsValue::Boolean(false))));
                    };
                    let key = inline_borrow!(key);
                    let target = target.borrow();
                    CodeResult::Return(Rc::new(RefCell::new(JsValue::Boolean(
                        target.properties.contains_key(&key)
                            && !target.non_enumerable.contains(&key),
                    ))))
                }),
            ),
        ),
    );
    object.borrow_mut().properties.insert(
        "valueOf".into(),
        new_runnable_with_object(
            function.clone(),
            object.clone(),
            "Object.prototype.valueOf",
            prebuild_runnable(
                env.clone(),
                Box::new(|_env, this, []| CodeResult::Return(this)),
            ),
        ),
    );
    object.borrow_mut().properties.insert(
        "valueOf".into(),
        new_runnable_with_object(
            function.clone(),
            object.clone(),
            "Object.prototype.valueOf",
            prebuild_runnable(
                env.clone(),
                Box::new(|_env, this, []| CodeResult::Return(this)),
            ),
        ),
    );
    object.borrow_mut().properties.insert(
        "toString".into(),
        new_runnable_with_object(
            function.clone(),
            object.clone(),
            "Object.prototype.toString",
            prebuild_runnable(
                env.clone(),
                Box::new(|_env, this, []| {
                    let tag = match inline_borrow!(this) {
                        JsValue::Null => "Null",
                        JsValue::Undefined => "Undefined",
                        JsValue::Prototype(object)
                            if prebuild::regex::has_regexp_brand(&object) =>
                        {
                            "RegExp"
                        }
                        JsValue::Prototype(object) => object
                            .borrow()
                            .name
                            .map(|name| match name {
                                "Array" => "Array",
                                "Function" => "Function",
                                "RegExp" => "RegExp",
                                "Error" | "TypeError" | "SyntaxError" => "Error",
                                _ => "Object",
                            })
                            .unwrap_or("Object"),
                        JsValue::Function(_) => "Function",
                        JsValue::String(_) => "String",
                        JsValue::Number(_) => "Number",
                        JsValue::BigInt(_) => "BigInt",
                        JsValue::Boolean(_) => "Boolean",
                        JsValue::Symbol(_, _) => "Symbol",
                        _ => "Object",
                    };
                    CodeResult::Return(Rc::new(RefCell::new(JsValue::String(format!(
                        "[object {tag}]"
                    )))))
                }),
            ),
        ),
    );
    object.borrow_mut().properties.insert(
        PROTOTYPE_NAME.into(),
        Rc::new(RefCell::new(JsValue::Prototype(object.clone()))),
    );

    let reflect = Prototype::new_child(object.clone(), Some("Reflect"), []);
    reflect.borrow_mut().properties.insert(
        "construct".into(),
        new_runnable_with_object(
            function.clone(),
            object.clone(),
            "Reflect.construct",
            prebuild_runnable(
                env.clone(),
                Box::new(|mem, _, [_target, _arguments, new_target]| {
                    if !is_constructor(&new_target) {
                        return type_error(mem);
                    }
                    CodeResult::Return(Rc::new(RefCell::new(JsValue::Undefined)))
                }),
            ),
        ),
    );
    env.mem.borrow_mut().properties.insert(
        "Reflect".into(),
        Rc::new(RefCell::new(JsValue::Prototype(reflect))),
    );

    object.borrow_mut().properties.insert(
        "create".into(),
        new_runnable_with_object(
            function.clone(),
            object.clone(),
            "Object.create",
            prebuild_runnable_direct(
                env.clone(),
                Box::new(|_mem, _this, arguments| {
                    CodeResult::Return(Rc::new(RefCell::new(
                        if let Some(proto) = arguments.first() {
                            if let JsValue::Prototype(ref proto_obj) = inline_borrow!(proto) {
                                JsValue::Prototype(Prototype::new_child(
                                    proto_obj.clone(),
                                    None,
                                    [],
                                ))
                            } else {
                                JsValue::Undefined
                            }
                        } else {
                            JsValue::Undefined
                        },
                    )))
                }),
            ),
        ),
    );

    function.borrow_mut().properties.insert(
        "call".into(),
        new_runnable_with_object(
            function.clone(),
            object.clone(),
            "Function.call",
            prebuild_runnable_direct(
                env.clone(),
                Box::new(|env, this, arguments| {
                    if let JsValue::Prototype(ref func_proto) = inline_borrow!(this) {
                        let this_arg = arguments
                            .first()
                            .cloned()
                            .unwrap_or_else(|| Rc::new(RefCell::new(JsValue::Undefined)));
                        let params: Vec<Rc<RefCell<JsValue>>> =
                            arguments.iter().skip(1).cloned().collect();
                        crate::run_function_object(
                            func_proto.clone(),
                            this_arg,
                            params,
                            env.logger.clone(),
                        )
                    } else {
                        CodeResult::Return(Rc::new(RefCell::new(JsValue::Undefined)))
                    }
                }),
            ),
        ),
    );

    function.borrow_mut().properties.insert(
        "apply".into(),
        new_runnable_with_object(
            function.clone(),
            object.clone(),
            "Function.apply",
            prebuild_runnable_direct(
                env.clone(),
                Box::new(|env, this, arguments| {
                    let Some(function) = Prototype::callable_object(&this) else {
                        return CodeResult::Error(Rc::new(RefCell::new(JsValue::String(
                            "Function.apply receiver is not callable".to_owned(),
                        ))));
                    };
                    let this_argument = arguments
                        .first()
                        .cloned()
                        .unwrap_or_else(|| Rc::new(RefCell::new(JsValue::Undefined)));
                    let parameters = match arguments
                        .get(1)
                        .map(|value| inline_borrow!(value.clone()))
                    {
                        None | Some(JsValue::Undefined) | Some(JsValue::Null) => Vec::new(),
                        Some(JsValue::String(string)) => string
                            .chars()
                            .map(|character| {
                                Rc::new(RefCell::new(JsValue::String(character.to_string())))
                            })
                            .collect(),
                        Some(JsValue::Prototype(array_like)) => {
                            let length = Prototype::find(array_like.clone(), &"length".into()).1;
                            let length = match inline_borrow!(length) {
                                JsValue::BigInt(length) if length > 0 => length as usize,
                                JsValue::Number(length) if length.is_finite() && length > 0.0 => {
                                    (length.floor() as usize).min(1_000_000)
                                }
                                JsValue::String(length) => {
                                    length.parse::<usize>().unwrap_or(0).min(1_000_000)
                                }
                                _ => 0,
                            };
                            (0..length)
                                .map(|index| {
                                    Prototype::find(
                                        array_like.clone(),
                                        &JsValue::BigInt(index as i64),
                                    )
                                    .1
                                })
                                .collect()
                        }
                        Some(_) => {
                            return CodeResult::Error(Rc::new(RefCell::new(JsValue::String(
                                "Function.apply arguments must be array-like".to_owned(),
                            ))));
                        }
                    };
                    run_function_object(function, this_argument, parameters, env.logger.clone())
                }),
            ),
        ),
    );

    prebuild_symbol(env.clone());
    prebuild_symbol_registry(env.clone());
    let symbol = Prototype::find(env.mem.clone(), &stringify!(Symbol).into())
        .1
        .borrow()
        .unwrap_proto("prebuild_prototypes for Symbol");
    let has_instance = inline_borrow!(Prototype::find(symbol, &"hasInstance".into()).1);
    let has_instance_function = new_runnable(
        function.clone(),
        "Function.[hasInstance]",
        prebuild_runnable(
            env.clone(),
            Box::new(|_, this, [instance]| {
                let JsValue::Prototype(function) = inline_borrow!(this) else {
                    return CodeResult::Return(Rc::new(RefCell::new(JsValue::Boolean(false))));
                };
                let Some((_, prototype)) = Prototype::opt_find(function, &PROTOTYPE_NAME.into())
                else {
                    return CodeResult::Return(Rc::new(RefCell::new(JsValue::Boolean(false))));
                };
                let JsValue::Prototype(prototype) = inline_borrow!(prototype) else {
                    return CodeResult::Return(Rc::new(RefCell::new(JsValue::Boolean(false))));
                };
                let JsValue::Prototype(mut instance) = inline_borrow!(instance) else {
                    return CodeResult::Return(Rc::new(RefCell::new(JsValue::Boolean(false))));
                };
                loop {
                    let Some(parent) = instance.borrow().parent() else {
                        break;
                    };
                    if Rc::ptr_eq(&parent, &prototype) {
                        return CodeResult::Return(Rc::new(RefCell::new(JsValue::Boolean(true))));
                    }
                    instance = parent;
                }
                CodeResult::Return(Rc::new(RefCell::new(JsValue::Boolean(false))))
            }),
        ),
    );
    function
        .borrow_mut()
        .properties
        .insert(has_instance, has_instance_function);
    let function_for_bind = function.clone();
    let object_for_bind = object.clone();
    function.borrow_mut().properties.insert(
        "bind".into(),
        new_runnable_with_object(
            function_for_bind.clone(),
            object_for_bind.clone(),
            "Function.bind",
            prebuild_runnable_direct(
                env.clone(),
                Box::new(move |env, this, arguments| {
                    let JsValue::Prototype(target) = inline_borrow!(this) else {
                        return CodeResult::Return(Rc::new(RefCell::new(JsValue::Undefined)));
                    };
                    let bound_this = arguments
                        .first()
                        .cloned()
                        .unwrap_or_else(|| Rc::new(RefCell::new(JsValue::Undefined)));
                    let target = target.clone();
                    let bound_arguments = arguments.into_iter().skip(1).collect::<Vec<_>>();
                    CodeResult::Return(new_runnable_with_object(
                        function_for_bind.clone(),
                        object_for_bind.clone(),
                        "Function.bound",
                        prebuild_runnable_direct(
                            env.clone(),
                            Box::new(move |env, _, arguments| {
                                let mut call_arguments = bound_arguments.clone();
                                call_arguments.extend(arguments);
                                run_function_object(
                                    target.clone(),
                                    bound_this.clone(),
                                    call_arguments,
                                    env.logger.clone(),
                                )
                            }),
                        ),
                    ))
                }),
            ),
        ),
    );
    prebuild_iterator(env.clone());
    prebuild_array(env.clone());
    prebuild_collections(env.clone());
    prebuild_url_search_params(env.clone());
    let array = Prototype::find(env.mem.clone(), &stringify!(Array).into())
        .1
        .borrow()
        .unwrap_proto("prebuild_prototypes for Array");
    array.borrow_mut().properties.insert(
        PROTOTYPE_NAME.into(),
        Rc::new(RefCell::new(JsValue::Prototype(array.clone()))),
    );
    prebuild::array::prebuild_array_static_methods(env.clone());
    prebuild_date(env.clone());
    prebuild_string(env.clone());
    prebuild_number(env.clone());
    prebuild::number::prebuild_numeric_parsers(env.clone());
    prebuild::promise::prebuild_promise(env.clone());
    prebuild::json::prebuild_json(env.clone());
    prebuild::uri::prebuild_uri(env.clone());
    prebuild_math(env.clone());
    prebuild_console(env.clone());
    prebuild_error(env.clone());
    prebuild_type_error(env.clone());
    prebuild_syntax_error(env.clone());
    prebuild_uri_error(env.clone());
    prebuild_uri(env.clone());
    env.mem.borrow().properties[&JsValue::String("console".to_owned())]
        .borrow()
        .unwrap_proto("prebuild_prototypes adding config to console")
        .borrow_mut()
        .properties
        .insert(
            JsValue::String("__config__".to_owned()),
            Rc::new(RefCell::new(JsValue::Prototype(console_config(
                env.clone(),
            )))),
        );
    prebuild_itergen(env.clone());
    env.mem.borrow_mut().properties.insert(
        "NaN".into(),
        Rc::new(RefCell::new(JsValue::Number(f64::NAN))),
    );
    env.mem.borrow_mut().properties.insert(
        "Infinity".into(),
        Rc::new(RefCell::new(JsValue::Number(f64::INFINITY))),
    );
    prebuild_regex(env.clone());
    mark_builtin_properties_non_enumerable(&env.mem);
    env.mem
}

fn mark_builtin_properties_non_enumerable(root: &Rc<RefCell<Prototype>>) {
    let mut pending = vec![root.clone()];
    let mut visited = HashSet::new();
    while let Some(object) = pending.pop() {
        if !visited.insert(Rc::as_ptr(&object) as usize) {
            continue;
        }
        let children = {
            let mut object = object.borrow_mut();
            let keys = object.properties.keys().cloned().collect::<Vec<_>>();
            let children = object
                .properties
                .values()
                .filter_map(|value| match &*value.borrow() {
                    JsValue::Prototype(child) => Some(child.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            object.non_enumerable.extend(keys);
            children
        };
        pending.extend(children);
    }
}

/// Initializes the built-in objects and returns an environment ready for runtime configuration.
pub fn prebuild_environment(
    console_config: impl Fn(Environment) -> Rc<RefCell<Prototype>>,
    logger: Rc<RefCell<dyn Logger>>,
) -> Environment {
    Environment {
        mem: prebuild_prototypes(console_config, logger.clone()),
        logger,
    }
}

fn is_constructor(value: &Rc<RefCell<JsValue>>) -> bool {
    let JsValue::Prototype(object) = inline_borrow!(value.clone()) else {
        return false;
    };
    if Prototype::opt_find(object.clone(), &RUNNABLE.into()).is_none() {
        return false;
    }
    !matches!(
        Prototype::opt_find(object, &"__constructable__".into())
            .map(|(_, value)| inline_borrow!(value)),
        Some(JsValue::Boolean(false))
    )
}

fn type_error(env: Environment) -> CodeResult {
    let error = Prototype::find(env.mem, &stringify!(TypeError).into())
        .1
        .borrow()
        .unwrap_proto("Reflect.construct for TypeError");
    let constructor = Rc::new(RefCell::new(JsValue::Prototype(error.clone())));
    CodeResult::Error(Rc::new(RefCell::new(JsValue::Prototype(
        Prototype::new_child(error, None, [("constructor".into(), constructor)]),
    ))))
}

const RUNNABLE: &str = "__!@#$%^&*()__";
const ARGUMENTS: &str = "arguments";
