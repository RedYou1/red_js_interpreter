use std::{cell::RefCell, rc::Rc};

use crate::{
    Code, CodeIndex, CodeResult, Environment, JsValue, LogLevel, Prototype, RUNNABLE, handle_error,
    inline_borrow,
    parser::expr::{Expr, expand_spread},
    run_function_object, run_generator_object, run_sub,
};

#[derive(Debug)]
pub struct Call {
    pub func: Box<dyn Expr>,
    pub args: Vec<Box<dyn Expr>>,
}

impl Expr for Call {
    fn compile(&self, env: Environment) -> Vec<Code> {
        let func = self.func.compile(env.clone());
        let args: Vec<Vec<Code>> = self
            .args
            .iter()
            .map(|arg| arg.compile(env.clone()))
            .collect();
        let expression = format!("{self:?}");
        vec![Box::new(move |env, _| {
            env.logger
                .borrow_mut()
                .logln_str(LogLevel::Trace, "Entering Expr::Call");
            let (func, this) = match run_sub(&func, env.clone(), &mut CodeIndex::new()) {
                CodeResult::Normal(res) => (res, Rc::new(RefCell::new(JsValue::Undefined))),
                CodeResult::NormalMember(res, of, _) => {
                    (res, Rc::new(RefCell::new(JsValue::Prototype(of))))
                }
                e => return e,
            };
            let func_proto = match inline_borrow!(func.clone()) {
                JsValue::Prototype(function) => function,
                other => panic!("expr::Call {expression} received {other:?} with receiver {this:?}"),
            };
            let mut args_evaluated: Vec<Rc<RefCell<JsValue>>> = Vec::new();
            for arg in args.iter() {
                match run_sub(arg, env.clone(), &mut CodeIndex::new()) {
                    CodeResult::Normal(res) | CodeResult::NormalMember(res, _, _) => {
                        if let Some(spread) = expand_spread(&res, &expression) {
                            args_evaluated.extend(spread);
                        } else {
                            args_evaluated.push(res);
                        }
                    }
                    e => return e,
                }
            }
            let args = args_evaluated;
            let out = match *Prototype::find(func_proto.clone(), &RUNNABLE.into())
                .1
                .borrow()
            {
                JsValue::Function(_) => {
                    handle_error!(run_function_object(
                        func_proto,
                        this,
                        args,
                        env.logger.clone()
                    ))
                }
                JsValue::Generator(_) => Rc::new(RefCell::new(JsValue::Prototype(
                    run_generator_object(func_proto, this, args, env.logger.clone()).into_proto(
                        inline_borrow!(
                            Prototype::find(env.mem.clone(), &stringify!(Generator).into()).1
                        )
                        .unwrap_proto("expr::Call Generator not proto"),
                    ),
                ))),
                _ => {
                    let func = inline_borrow!(func.clone()).unwrap_proto("func not proto");
                    if func.borrow().name.is_some() {
                        let t = func
                            .borrow()
                            .properties
                            .get(&"constructor".into())
                            .unwrap_or_else(|| {
                                env.logger.borrow_mut().logln_str(
                                    LogLevel::Fatal,
                                    "Expr::Call object has no constructor property",
                                );
                                panic!("call an obj without a constructor")
                            })
                            .clone();
                        let func_proto =
                            inline_borrow!(t).unwrap_proto("call an obj without a constructor");
                        match *Prototype::find(func_proto.clone(), &RUNNABLE.into())
                            .1
                            .borrow()
                        {
                            JsValue::Function(_) => {
                                handle_error!(run_function_object(
                                    func_proto,
                                    this,
                                    args,
                                    env.logger.clone()
                                ))
                            }
                            JsValue::Generator(_) => Rc::new(RefCell::new(JsValue::Prototype(
                                run_generator_object(func_proto, this, args, env.logger.clone())
                                    .into_proto(
                                        inline_borrow!(
                                            Prototype::find(
                                                env.mem.clone(),
                                                &stringify!(Generator).into()
                                            )
                                            .1
                                        )
                                        .unwrap_proto("expr::Call Generator not proto 2"),
                                    ),
                            ))),
                            _ => {
                                env.logger.borrow_mut().logln_str(
                                    LogLevel::Fatal,
                                    "Expr::Call constructor is not a function or generator",
                                );
                                panic!("call a none function or generator 2 {:?}", func)
                            }
                        }
                    } else {
                        env.logger.borrow_mut().logln_str(
                            LogLevel::Fatal,
                            "Expr::Call target is not a function, generator, or constructable object",
                        );
                        panic!("call a none function or generator for {expression}: {func:?}");
                    }
                }
            };
            env.logger.borrow_mut().logln(LogLevel::Trace, &|| {
                format!("Exiting Expr::Call result={:?}", out)
            });
            CodeResult::Normal(out)
        })]
    }
    fn duplicate(&self) -> Box<dyn Expr> {
        Box::new(Self {
            func: self.func.as_ref().duplicate(),
            args: self.args.iter().map(|t| t.as_ref().duplicate()).collect(),
        })
    }
}

#[derive(Debug)]
pub struct OptionalCall {
    pub func: Box<dyn Expr>,
    pub args: Vec<Box<dyn Expr>>,
}

impl Expr for OptionalCall {
    fn compile(&self, environment: Environment) -> Vec<Code> {
        let expression = format!("{self:?}");
        let func = self.func.compile(environment.clone());
        let args = self
            .args
            .iter()
            .map(|argument| argument.compile(environment.clone()))
            .collect::<Vec<_>>();
        vec![Box::new(move |environment, _| {
            let (function, this) = match run_sub(&func, environment.clone(), &mut CodeIndex::new())
            {
                CodeResult::Normal(function) => {
                    (function, Rc::new(RefCell::new(JsValue::Undefined)))
                }
                CodeResult::NormalMember(function, owner, _) => {
                    (function, Rc::new(RefCell::new(JsValue::Prototype(owner))))
                }
                result => return result,
            };
            if matches!(
                inline_borrow!(function.clone()),
                JsValue::Null | JsValue::Undefined
            ) {
                return CodeResult::Normal(Rc::new(RefCell::new(JsValue::Undefined)));
            }
            let function = function.borrow().unwrap_proto("optional call target");
            let mut evaluated_arguments = Vec::new();
            for argument in &args {
                let result = match run_sub(argument, environment.clone(), &mut CodeIndex::new()) {
                    CodeResult::Normal(value) | CodeResult::NormalMember(value, _, _) => value,
                    result => return result,
                };
                if let Some(spread) = crate::parser::expr::expand_spread(&result, &expression) {
                    evaluated_arguments.extend(spread);
                } else {
                    evaluated_arguments.push(result);
                }
            }
            if !matches!(
                inline_borrow!(Prototype::find(function.clone(), &RUNNABLE.into()).1),
                JsValue::Function(_)
            ) {
                return CodeResult::Normal(Rc::new(RefCell::new(JsValue::Undefined)));
            }
            match run_function_object(
                function,
                this,
                evaluated_arguments,
                environment.logger.clone(),
            ) {
                CodeResult::Normal(value)
                | CodeResult::NormalMember(value, _, _)
                | CodeResult::Return(value) => CodeResult::Normal(value),
                result => result,
            }
        })]
    }

    fn duplicate(&self) -> Box<dyn Expr> {
        Box::new(Self {
            func: self.func.duplicate(),
            args: self
                .args
                .iter()
                .map(|argument| argument.duplicate())
                .collect(),
        })
    }

    fn is_optional_chain(&self) -> bool {
        true
    }
}
