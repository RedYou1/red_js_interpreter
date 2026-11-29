use std::{cell::RefCell, rc::Rc};

use super::member::read_member_value;
use crate::{
    Code, CodeIndex, CodeResult, Environment, JsValue, LogLevel, Prototype, handle_return,
    inline_borrow,
    parser::{
        expr::{BinaryOp, Expr},
        lexer::Token,
        parser::Parser,
    },
    run_function_object, run_sub,
};

pub fn parse_declarations(parser: &mut Parser, lexical: bool) -> Vec<Box<dyn Expr>> {
    let mut declarations = Vec::new();
    loop {
        let declaration: Box<dyn Expr> = match parser.tokens()[parser.index()] {
            Token::LBrace => {
                let declaration = super::ObjectDestructure::parse(parser);
                if !lexical {
                    for name in declaration.binding_names() {
                        parser.register_var(name);
                    }
                }
                Box::new(declaration)
            }
            Token::LBracket => {
                let declaration = super::ArrayDestructure::parse(parser);
                if !lexical {
                    for name in declaration.binding_names() {
                        parser.register_var(name);
                    }
                }
                Box::new(declaration)
            }
            _ => Box::new(VarDecl::parse(parser, lexical)),
        };
        declarations.push(declaration);
        if parser.tokens()[parser.index()] != Token::Comma {
            break;
        }
        parser.bump();
    }
    declarations
}

#[derive(Debug)]
pub struct Assign {
    pub target: Box<dyn Expr>,
    pub value: Box<dyn Expr>,
    pub logical_operator: Option<BinaryOp>,
}

impl Expr for Assign {
    fn compile(&self, env: Environment) -> Vec<Code> {
        let target = self.target.compile_reference(env.clone());
        let value = self.value.compile(env.clone());
        let logical_operator = self.logical_operator.clone();
        vec![Box::new(move |env, _| {
            env.logger
                .borrow_mut()
                .logln_str(LogLevel::Trace, "Entering Expr::Assign");
            let (current, obj, key) = match run_sub(&target, env.clone(), &mut CodeIndex::new()) {
                CodeResult::NormalMember(current, obj, key) => {
                    let key_value = inline_borrow!(key.clone());
                    let obj = if std::rc::Rc::ptr_eq(&obj, &env.mem) {
                        Prototype::opt_find(obj.clone(), &key_value)
                            .map_or(obj, |(found_proto, _)| found_proto)
                    } else {
                        obj
                    };
                    (Some(current), obj, key)
                }
                CodeResult::Normal(key) => {
                    let key_value = inline_borrow!(key.clone());
                    let obj = Prototype::opt_find(env.mem.clone(), &key_value)
                        .map_or_else(|| env.mem.clone(), |(found_proto, _)| found_proto);
                    (None, obj, key)
                }
                result => return result,
            };
            if let Some(operator) = &logical_operator {
                let Some(current) = current else {
                    return assignment_error(
                        "logical assignment target did not resolve to a member",
                    );
                };
                let current = match read_member_value(&env, current, obj.clone(), key.clone()) {
                    CodeResult::Normal(value) | CodeResult::NormalMember(value, _, _) => value,
                    result => return result,
                };
                let current_value = inline_borrow!(current.clone());
                let should_assign = match operator {
                    BinaryOp::LogAnd => current_value.is_truthy(),
                    BinaryOp::LogOr => !current_value.is_truthy(),
                    BinaryOp::Nullish => {
                        matches!(current_value, JsValue::Null | JsValue::Undefined)
                    }
                    _ => unreachable!("logical assignment uses a logical operator"),
                };
                if !should_assign {
                    return CodeResult::Normal(current);
                }
                let value = handle_return!(run_sub(&value, env.clone(), &mut CodeIndex::new()));
                return assign_property(&env, obj, key, value);
            }
            let value = handle_return!(run_sub(&value, env.clone(), &mut CodeIndex::new()));
            assign_property(&env, obj, key, value)
        })]
    }
    fn duplicate(&self) -> Box<dyn Expr> {
        Box::new(Self {
            target: self.target.as_ref().duplicate(),
            value: self.value.as_ref().duplicate(),
            logical_operator: self.logical_operator.clone(),
        })
    }

    fn is_assignment_pattern_element(&self) -> bool {
        self.target.is_assignment_target()
    }
}

pub(crate) fn assign_property(
    environment: &Environment,
    object: Rc<RefCell<Prototype>>,
    key: Rc<RefCell<JsValue>>,
    assigned_value: Rc<RefCell<JsValue>>,
) -> CodeResult {
    let key_value = inline_borrow!(key);
    if let Some((_, descriptor)) = Prototype::find_descriptor(object.clone(), &key_value) {
        if descriptor.accessor {
            let Some(setter) = descriptor.setter else {
                return assignment_error("property has no setter");
            };
            let Some(setter) = Prototype::callable_object(&setter) else {
                return assignment_error("property setter is not callable");
            };
            return match run_function_object(
                setter,
                Rc::new(RefCell::new(JsValue::Prototype(object))),
                vec![assigned_value.clone()],
                environment.logger.clone(),
            ) {
                CodeResult::Error(error) => CodeResult::Error(error),
                _ => CodeResult::Normal(assigned_value),
            };
        }
        if !descriptor.writable {
            return assignment_error("property is not writable");
        }
    }
    object
        .borrow_mut()
        .properties
        .insert(key_value, assigned_value.clone());
    CodeResult::Normal(assigned_value)
}

fn assignment_error(message: &str) -> CodeResult {
    CodeResult::Error(Rc::new(RefCell::new(JsValue::String(message.to_owned()))))
}

#[derive(Debug)]
pub struct VarDecl {
    pub name: String,
    pub initializer: Option<Box<dyn Expr>>,
    pub lexical: bool,
}

impl VarDecl {
    pub fn parse(parser: &mut Parser, lexical: bool) -> Self {
        let name = parser.expect_ident();
        if !lexical {
            parser.register_var(name.clone());
        }
        parser.env.logger.borrow_mut().logln(LogLevel::Info, &|| {
            format!("Entering VarDecl::parse name={}", name)
        });
        let initializer: Option<Box<dyn Expr>> =
            if let Token::Assign(t) = &parser.tokens()[parser.index()] {
                assert_eq!(*t, Option::<BinaryOp>::None);
                parser.bump();
                Some(Box::new(parser.parse_expression(false)))
            } else {
                None
            };
        Self {
            name,
            initializer,
            lexical,
        }
    }
}

impl Expr for VarDecl {
    fn compile(&self, env: Environment) -> Vec<Code> {
        let name = self.name.clone();
        let lexical = self.lexical;
        let has_initializer = self.initializer.is_some();
        let code = self.initializer.compile(env);
        vec![Box::new(move |env, _| {
            env.logger.borrow_mut().logln(LogLevel::Trace, &|| {
                format!("Entering Expr::VarDecl name={}", name)
            });
            let value = handle_return!(run_sub(&code, env.clone(), &mut CodeIndex::new()));
            if !lexical
                && !has_initializer
                && Prototype::opt_find(env.mem.clone(), &name.as_str().into()).is_some()
            {
                return CodeResult::Normal(Rc::new(RefCell::new(JsValue::Undefined)));
            }
            env.mem
                .borrow_mut()
                .properties
                .insert(name.clone().into(), value.clone());
            if lexical {
                env.mem
                    .borrow_mut()
                    .non_enumerable
                    .insert(name.clone().into());
            }
            env.logger.borrow_mut().logln(LogLevel::Trace, &|| {
                format!("Exiting Expr::VarDecl name={} value={:?}", name, value)
            });
            CodeResult::Normal(Rc::new(RefCell::new(JsValue::Undefined)))
        })]
    }
    fn duplicate(&self) -> Box<dyn Expr> {
        Box::new(Self {
            name: self.name.clone(),
            initializer: self.initializer.as_ref().map(|a| a.as_ref().duplicate()),
            lexical: self.lexical,
        })
    }
}
