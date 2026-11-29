use crate::prebuild::prelude::*;

new_class!(
    prebuild_symbol,
    Symbol,
    Object,
    iterator, JsValue::Symbol(rand::random(), Box::new(JsValue::String("Symbol.iterator".to_owned()))),
    hasInstance, JsValue::Symbol(rand::random(), Box::new(JsValue::String("Symbol.hasInstance".to_owned())));
    constructor, fn, |_, _, [value]| {
        CodeResult::Return(Rc::new(RefCell::new(JsValue::Symbol(rand::random(), Box::new(inline_borrow!(value))))))
    };
);

pub fn prebuild_symbol_registry(env: Environment) {
    let symbol = Prototype::find(env.mem.clone(), &stringify!(Symbol).into())
        .1
        .borrow()
        .unwrap_proto("prebuild_symbol_registry for Symbol");
    let function = Prototype::find(env.mem.clone(), &stringify!(Function).into())
        .1
        .borrow()
        .unwrap_proto("prebuild_symbol_registry for Function");
    let registry = Rc::new(RefCell::new(HashMap::<String, JsValue>::new()));

    let for_registry = registry.clone();
    let for_method = new_runnable(
        function.clone(),
        "Symbol.for",
        prebuild_runnable(
            env.clone(),
            Box::new(move |_, _, [key]| {
                let key = inline_borrow!(key).print();
                let symbol = for_registry
                    .borrow_mut()
                    .entry(key.clone())
                    .or_insert_with(|| {
                        JsValue::Symbol(rand::random(), Box::new(JsValue::String(key)))
                    })
                    .clone();
                CodeResult::Return(Rc::new(RefCell::new(symbol)))
            }),
        ),
    );

    let key_for_registry = registry;
    let key_for_method = new_runnable(
        function,
        "Symbol.keyFor",
        prebuild_runnable(
            env,
            Box::new(move |_, _, [value]| {
                let key = match inline_borrow!(value) {
                    JsValue::Symbol(id, _) => key_for_registry
                        .borrow()
                        .iter()
                        .find_map(|(key, symbol)| {
                            matches!(symbol, JsValue::Symbol(registered, _) if *registered == id)
                                .then(|| key.clone())
                        })
                        .map_or(JsValue::Undefined, JsValue::String),
                    _ => JsValue::Undefined,
                };
                CodeResult::Return(Rc::new(RefCell::new(key)))
            }),
        ),
    );

    symbol
        .borrow_mut()
        .properties
        .insert("for".into(), for_method);
    symbol
        .borrow_mut()
        .properties
        .insert("keyFor".into(), key_for_method);
}
// Symbol.hasInstance, fn, |_, _, [instance]| {
//     CodeResult::Return(Rc::new(RefCell::new(JsValue::Boolean(true))))
// }
