use crate::prebuild::prelude::*;
use crate::{LogLevel, handle_error};

#[cfg(test)]
pub const CONSOLE_LOGS: &str = "__$G%RH^&$%E$WG#ESOVBT__";

/// %o Outputs a JavaScript object.<br>
/// %d or %i Outputs an integer.<br>
/// %s Outputs a string.<br>
/// %f Outputs a floating-point value.<br>
pub fn default_console_config(env: Environment) -> Rc<RefCell<Prototype>> {
    let function = Prototype::find(env.mem.clone(), &stringify!(Function).into())
        .1
        .borrow()
        .unwrap_proto("default_console_config for Function");
    let simple = new_runnable(
        function.clone(),
        "console.format.simple",
        prebuild_runnable(
            env.clone(),
            Box::new(|_, _, [value]| {
                CodeResult::Return(Rc::new(RefCell::new(JsValue::String(
                    value.borrow().print(),
                ))))
            }),
        ),
    );
    let digit = new_runnable(
        function.clone(),
        "console.format.digit",
        prebuild_runnable(
            env.clone(),
            Box::new(|_, _, [value]| {
                CodeResult::Return(Rc::new(RefCell::new(JsValue::String(
                    match inline_borrow!(value) {
                        JsValue::BigInt(d) => d.to_string(),
                        JsValue::Number(n) => format!("{:.0}", n.floor()),
                        JsValue::Boolean(b) => {
                            if b {
                                "1".to_owned()
                            } else {
                                "0".to_owned()
                            }
                        }
                        value => panic!("to_string format not an integer: {}", value.print()),
                    },
                ))))
            }),
        ),
    );
    Rc::new(RefCell::new(Prototype {
        name: None,
        properties: HashMap::from([
            (JsValue::String("o".to_owned()), simple.clone()),
            (JsValue::String("d".to_owned()), digit.clone()),
            (JsValue::String("i".to_owned()), digit),
            (JsValue::String("s".to_owned()), simple),
            (
                JsValue::String("f".to_owned()),
                new_runnable(
                    function.clone(),
                    "console.format.float",
                    prebuild_runnable(
                        env.clone(),
                        Box::new(|_, _, [value]| {
                            CodeResult::Return(Rc::new(RefCell::new(JsValue::String(
                                match inline_borrow!(value) {
                                    JsValue::BigInt(d) => (d as f64).to_string(),
                                    JsValue::Number(n) => n.to_string(),
                                    JsValue::Boolean(b) => {
                                        if b {
                                            "1.0".to_owned()
                                        } else {
                                            "0.0".to_owned()
                                        }
                                    }
                                    value => {
                                        panic!("to_string format not an integer: {}", value.print())
                                    }
                                },
                            ))))
                        }),
                    ),
                ),
            ),
        ]),
        property_descriptors: HashMap::new(),
        non_enumerable: std::collections::HashSet::new(),
        formating: false,
    }))
}

#[cfg(test)]
pub struct Loggable<'a, T> {
    pub logger: &'a fn(&mut T, String),
    pub data: T,
}

#[cfg(test)]
fn push_to_logs(console: Rc<RefCell<Prototype>>, text: String) {
    let JsValue::BigInt(logger_ptr) =
        *Prototype::find(console, &JsValue::String(CONSOLE_LOGS.to_owned()))
            .1
            .borrow()
    else {
        return;
    };
    let loggable: &mut Loggable<()> =
        unsafe { (logger_ptr as *mut Loggable<()>).as_mut_unchecked() };
    let logger = loggable.logger;
    let data = &mut loggable.data;
    for line in text.split('\n') {
        logger(data, line.to_owned());
    }
}

new_class!(
    prebuild_console,
    console,
    Object,
    __config__,JsValue::Null;
    log, fn_direct, |env, this, arguments| {
        if arguments.is_empty() {
            println!();

            #[cfg(test)]
            push_to_logs(this.borrow().unwrap_proto("Console.log for this"), "".to_owned());
        }else if let Some(JsValue::String(format)) = arguments.first().map(|t| inline_borrow!(t)) && format.contains("%"){
            let config = Prototype::find(this.borrow().unwrap_proto("Console.log for this"), &JsValue::String("__config__".to_owned())).1.borrow().unwrap_proto("Console.log for __config__");
            let mut text = String::new();
            let mut argi:usize = 1;

            let mut format = format.as_str();
            while !format.is_empty(){
                let i = format.find('%');
                if let Some(i) = i {
                    if i > 0 {
                        text += &format[..i];
                    }
                    format = &format[(i+1)..];
                }else {
                    text += format;
                    break;
                }
                if format.is_empty() {
                    env.logger.borrow_mut().logln_str(
                        LogLevel::Fatal,
                        "console.log formatter received a trailing '%' specifier",
                    );
                    panic!("console format end with %");
                }
                let formater = format[0..=0].to_owned();
                format = &format[1..];

                if formater == "%" {
                    text += "%";
                    continue;
                }

                let JsValue::Prototype(ref formater) = inline_borrow!(Prototype::find(config.clone(), &JsValue::String(formater.clone())).1) else {
                    env.logger.borrow_mut().logln(LogLevel::Fatal, &||format!("console.log formatter not found specifier={formater}"));
                    panic!("console formater {formater} not found")
                };
                let JsValue::String(ref res) = inline_borrow!(handle_error!(run_function_object(formater.clone(), Rc::new(RefCell::new(JsValue::Undefined)), vec![arguments[argi].clone()], env.logger.clone()))) else {
                    env.logger.borrow_mut().logln(LogLevel::Fatal, &||format!("console.log formatter returned a non-string specifier={formater:?}"));
                    panic!("console formater didnt returned a string")
                };
                argi += 1;
                text += res;
            }

            env.logger.borrow_mut().logln(LogLevel::Trace, &||format!("console.log formatted output={text}"));
            println!("{text}");

            #[cfg(test)]
            push_to_logs(this.borrow().unwrap_proto("Console.log for this"), text);
        } else {
            let text = arguments.iter().map(|t| t.borrow().print()).collect::<Vec<String>>().join(" ");

            env.logger.borrow_mut().logln(LogLevel::Trace, &||format!("console.log output={text}"));
            println!("{text}");

            #[cfg(test)]
            push_to_logs(this.borrow().unwrap_proto("Console.log for this"), text);
        };
        CodeResult::Return(Rc::new(RefCell::new(JsValue::Undefined)))
    };
);
