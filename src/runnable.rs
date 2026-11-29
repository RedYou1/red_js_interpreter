use std::{cell::RefCell, fmt::Debug, rc::Rc};

use crate::{
    ARGUMENTS, CONSTRUCTOR_NAME, Code, CodeIndex, CodeResult, JsValue, LogLevel, Logger,
    PRIMITIVE_BOX_MARKER, PRIMITIVE_BOX_VALUE, PROTO_NAME, PROTOTYPE_NAME, Prototype, RUNNABLE,
    inline_borrow, new_array, run_sub,
};

pub struct Runnable {
    pub params: Vec<String>,
    pub excess: Option<String>,
    pub code: Vec<Code>,
    pub mem: Rc<RefCell<Prototype>>,
    pub lexical_this: Option<Rc<RefCell<JsValue>>>,
}

pub fn new_runnable_with_object(
    function: Rc<RefCell<Prototype>>,
    object_proto: Rc<RefCell<Prototype>>,
    name: &'static str,
    runnable: Runnable,
) -> Rc<RefCell<JsValue>> {
    let function_name = name.rsplit('.').next().unwrap_or(name);
    let function_obj = Rc::new(RefCell::new(Prototype {
        name: Some(name),
        properties: std::collections::HashMap::from([
            (
                "name".into(),
                Rc::new(RefCell::new(JsValue::String(function_name.to_owned()))),
            ),
            (
                "length".into(),
                Rc::new(RefCell::new(JsValue::BigInt(runnable.params.len() as i64))),
            ),
        ]),
        property_descriptors: std::collections::HashMap::new(),
        non_enumerable: std::collections::HashSet::new(),
        formating: false,
    }));
    function_obj
        .borrow_mut()
        .non_enumerable
        .extend(["name".into(), "length".into()]);
    let prototype_obj = Prototype::new_child(
        object_proto,
        None,
        [(
            CONSTRUCTOR_NAME.into(),
            Rc::new(RefCell::new(JsValue::Prototype(function_obj.clone()))),
        )],
    );
    prototype_obj
        .borrow_mut()
        .non_enumerable
        .insert(CONSTRUCTOR_NAME.into());
    function_obj.borrow_mut().properties.insert(
        PROTO_NAME.into(),
        Rc::new(RefCell::new(JsValue::Prototype(function.clone()))),
    );
    function_obj.borrow_mut().properties.insert(
        RUNNABLE.into(),
        Rc::new(RefCell::new(JsValue::Function(Rc::new(runnable)))),
    );
    function_obj.borrow_mut().properties.insert(
        PROTOTYPE_NAME.into(),
        Rc::new(RefCell::new(JsValue::Prototype(prototype_obj))),
    );
    Rc::new(RefCell::new(JsValue::Prototype(function_obj)))
}

pub fn new_builtin_runnable_with_object(
    function: Rc<RefCell<Prototype>>,
    object_proto: Rc<RefCell<Prototype>>,
    name: &'static str,
    runnable: Runnable,
) -> Rc<RefCell<JsValue>> {
    let function_object = new_runnable_with_object(function, object_proto, name, runnable);
    let function_prototype = function_object
        .borrow()
        .unwrap_proto("builtin function object");
    function_prototype
        .borrow_mut()
        .properties
        .remove(&PROTOTYPE_NAME.into());
    function_object
}

pub fn new_builtin_runnable(
    function: Rc<RefCell<Prototype>>,
    name: &'static str,
    runnable: Runnable,
) -> Rc<RefCell<JsValue>> {
    let object_proto = function
        .borrow()
        .parent()
        .expect("Function prototype should inherit from Object");
    new_builtin_runnable_with_object(function, object_proto, name, runnable)
}

pub fn new_runnable(
    function: Rc<RefCell<Prototype>>,
    name: &'static str,
    runnable: Runnable,
) -> Rc<RefCell<JsValue>> {
    let object_proto = function
        .borrow()
        .parent()
        .expect("Function prototype should inherit from Object");
    new_runnable_with_object(function, object_proto, name, runnable)
}

pub fn run_function_object(
    func: Rc<RefCell<Prototype>>,
    this: Rc<RefCell<JsValue>>,
    params: Vec<Rc<RefCell<JsValue>>>,
    logger: Rc<RefCell<dyn Logger>>,
) -> CodeResult {
    let JsValue::Function(ref runnable) =
        inline_borrow!(inline_borrow!(func.clone()).properties[&RUNNABLE.into()].clone())
    else {
        logger.borrow_mut().logln(LogLevel::Fatal, &|| {
            format!("run_function_object received a non-runnable function object: {func:?}")
        });
        panic!("func not runnable")
    };
    logger.borrow_mut().logln(LogLevel::Trace, &|| {
        format!(
            "run_function_object: {}({:?})",
            func.borrow().name.unwrap_or("anonymous"),
            params
        )
    });
    let mem = runnable.mem.clone();

    let proto = Rc::new(RefCell::new(Prototype {
        name: None,
        properties: runnable
            .params
            .iter()
            .enumerate()
            .map(|(index, name)| {
                (
                    name.as_str().into(),
                    params
                        .get(index)
                        .cloned()
                        .unwrap_or_else(|| Rc::new(RefCell::new(JsValue::Undefined))),
                )
            })
            .collect(),
        property_descriptors: std::collections::HashMap::new(),
        non_enumerable: std::collections::HashSet::new(),
        formating: false,
    }));
    proto.borrow_mut().properties.insert(
        PROTO_NAME.into(),
        Rc::new(RefCell::new(JsValue::Prototype(mem.clone()))),
    );
    let JsValue::Prototype(array) =
        inline_borrow!(Prototype::find(mem.clone(), &stringify!(Array).into()).1)
    else {
        logger.borrow_mut().logln_str(
            LogLevel::Fatal,
            "run_function_object could not locate the Array prototype",
        );
        panic!("Array not found")
    };
    if let Some(excess) = &runnable.excess {
        proto.borrow_mut().properties.insert(
            excess.as_str().into(),
            new_array(
                array,
                params.iter().skip(runnable.params.len()).cloned().collect(),
                logger.clone(),
            ),
        );
    }
    proto.borrow_mut().properties.insert(
        ARGUMENTS.into(),
        new_array(
            Prototype::find(mem.clone(), &stringify!(Array).into())
                .1
                .borrow()
                .unwrap_proto("run_function_object get Array"),
            params,
            logger.clone(),
        ),
    );
    let this = runnable.lexical_this.clone().unwrap_or(this);
    let this = if let JsValue::Prototype(boxed) = inline_borrow!(this.clone())
        && matches!(
            inline_borrow!(Prototype::find(boxed.clone(), &PRIMITIVE_BOX_MARKER.into()).1),
            JsValue::Boolean(true)
        ) {
        Prototype::find(boxed, &PRIMITIVE_BOX_VALUE.into()).1
    } else {
        this
    };
    proto
        .borrow_mut()
        .properties
        .insert("this".into(), this.clone());
    if let JsValue::Prototype(obj) = inline_borrow!(this)
        && let JsValue::Prototype(class) =
            inline_borrow!(Prototype::find(obj.clone(), &PROTO_NAME.into()).1)
        && let JsValue::Prototype(super_val) =
            inline_borrow!(Prototype::find(class.clone(), &PROTO_NAME.into()).1)
        && let JsValue::Prototype(super_constructor) =
            inline_borrow!(Prototype::find(super_val.clone(), &"constructor".into()).1)
    {
        proto.borrow_mut().properties.insert(
            "super".into(),
            Rc::new(RefCell::new(JsValue::Prototype(super_constructor.clone()))),
        );
    }

    let res = run_sub(
        &runnable.code,
        crate::Environment { mem: proto, logger },
        &mut CodeIndex::new(),
    );
    match res {
        CodeResult::Return(_) | CodeResult::Error(_) => res,
        _ => CodeResult::Return(Rc::new(RefCell::new(JsValue::Undefined))),
    }
}

impl Debug for Runnable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runnable")
            .field("params", &self.params)
            .field("excess", &self.excess)
            .finish()
    }
}
