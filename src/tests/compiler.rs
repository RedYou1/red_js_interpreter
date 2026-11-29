use crate::{assert_result_fn, assert_result_with_extentions, tests::*};
use std::cell::Cell;

fn assert_result_complete(source: &str, expected: &[&str]) {
    let wanted = expected
        .iter()
        .map(|value| (*value).to_owned())
        .collect::<Vec<_>>();
    let mut data = AssertResultData {
        wanted: &wanted,
        current: 0,
    };
    let env = prebuild_prototypes_test(&mut Loggable::<i64> {
        logger: &(append as fn(&mut i64, String)),
        data: &mut data as *mut AssertResultData as i64,
    });
    let result = crate::parser::parse(source, env.clone()).compile_and_run(env);
    assert!(
        !matches!(result, crate::CodeResult::Error(_)),
        "script returned an error: {result:?}"
    );
    assert_eq!(
        data.current,
        wanted.len(),
        "not all expected output was produced"
    );
}

#[test]
fn custom_statement() {
    let executed = Rc::new(Cell::new(false));
    let mut extensions = crate::ParserExtensions::default();
    let executed_by_parser = executed.clone();
    extensions.register("runCustom", move |parser| {
        assert_eq!(
            parser.tokens()[parser.index()],
            crate::Token::Ident("runCustom".to_owned())
        );
        parser.bump();
        let executed_by_compile = executed_by_parser.clone();
        crate::CustomExpression::new(move || {
            let executed = executed_by_compile.clone();
            Box::new(move |mem| {
                executed.set(true);
                mem.borrow_mut()
                    .properties
                    .get_mut(&JsValue::String("i".to_owned()))
                    .expect("const code")
                    .replace(JsValue::BigInt(8));
                crate::CodeResult::Normal(Rc::new(RefCell::new(JsValue::Undefined)))
            })
        })
    });

    assert_result_with_extentions!("var i = 5;runCustom;console.log(i);", extensions, "8");

    assert!(executed.get());
}

#[test]
fn test_logical_assignment_short_circuits_and_evaluates_target_once() {
    assert_result_complete(
        r#"
    let target = { truthy: "keep", falsy: "", empty: null };
    let targetCalls = 0;
    let rightCalls = 0;
    function getTarget() { targetCalls++; return target; }
    function right() { rightCalls++; return "replace"; }
    getTarget().truthy ||= right();
    getTarget().falsy &&= right();
    getTarget().empty ??= right();
    console.log(target.truthy);
    console.log(target.falsy);
    console.log(target.empty);
    console.log(targetCalls);
    console.log(rightCalls);
    "#,
        &["keep", "", "replace", "3", "1"],
    );
}

#[test]
fn test_variable_declarations_support_multiple_declarators_and_patterns() {
    assert_result_complete(
        r#"
        const first = 'a', second = 'b', { value, ...rest } = { value: 'c', extra: 'd' };
        console.log(first + ':' + second + ':' + value + ':' + rest.extra);
        "#,
        &["a:b:c:d"],
    );
}

#[test]
fn test_of_is_a_contextual_identifier_outside_for_of() {
    assert_result_complete("const of = 'ready'; console.log(of);", &["ready"]);
}

#[test]
fn test_symbol_global_registry_preserves_identity_and_keys() {
    assert_result_complete(
        r#"
        const first = Symbol['for']('shared');
        const second = Symbol['for']('shared');
        console.log(first === second);
        console.log(Symbol.keyFor(first));
        console.log(Symbol.keyFor(Symbol('local')));
        "#,
        &["true", "shared", "undefined"],
    );
}

#[test]
fn test_function_apply_uses_receiver_and_array_arguments() {
    assert_result_complete(
        r#"
        function combine(left, right) { return this.prefix + left + right; }
        const result = combine.apply({ prefix: 'value:' }, ['a', 'b']);
        console.log(result);
        "#,
        &["value:ab"],
    );
}

#[test]
fn test_array_sort_supports_comparator_and_default_order() {
    assert_result_complete(
        r#"
        const values = [[50, 'later'], [25, 'earlier']];
        const sorted = values.sort((left, right) => left[0] - right[0]);
        console.log(sorted === values);
        console.log(sorted.map(entry => entry[1]).join(','));
        console.log(['b', 'a', 'c'].sort().join(','));
        "#,
        &["true", "earlier,later", "a,b,c"],
    );
}

#[test]
fn test_object_assign_copies_sources_and_getter_values() {
    assert_result_complete(
        r#"
        const target = { value: 'before' };
        const source = {
            get computed() { return 'getter'; }
        };
        const result = Object.assign(target, { value: 'after' }, source);
        console.log(result === target);
        console.log(target.value + ':' + target.computed);
        "#,
        &["true", "after:getter"],
    );
}

#[test]
fn test_set_and_weak_map_basic_operations() {
    assert_result_complete(
        r#"
        const item = {};
        const values = new Set([3, 1, 3]);
        values.add(item);
        const weak = new WeakMap();
        weak.set(item, 'mapped');
        console.log(values.has(3));
        console.log(values.size);
        console.log(values.has(item));
        console.log(values.delete(1));
        console.log(values.has(1));
        console.log(weak.get(item));
        console.log(weak.has(item));
        console.log(weak.delete(item));
        console.log(weak.has(item));
        "#,
        &[
            "true", "3", "true", "true", "false", "mapped", "true", "true", "false",
        ],
    );
}

#[test]
fn test_url_search_params_object_and_string_initializers() {
    assert_result_complete(
        r#"
        const objectParams = new URLSearchParams({ key: 'public key', version: '7' });
        console.log(objectParams.get('key'));
        console.log(objectParams.toString().includes('key=public+key'));
        const stringParams = new URLSearchParams('?x=one+two&x=three');
        console.log(stringParams.get('x'));
        console.log(stringParams.getAll('x').join(','));
        stringParams.set('x', 'updated');
        console.log(stringParams.toString());
        "#,
        &[
            "public key",
            "true",
            "one two",
            "one two,three",
            "x=updated",
        ],
    );
}

#[test]
fn test_spread_operand_includes_logical_fallback_expression() {
    assert_result_complete(
        r#"
        const missing = undefined;
        const values = [...missing || [], ...null ?? []];
        console.log(values.length);
        "#,
        &["0"],
    );
}

#[test]
fn test_arrow_factory_with_default_parameter_and_object_methods() {
    assert_result_complete(
        r#"
        const first = () => 'first',
            createFilter = (options = {}) => {
            let current;
            return {
                setup(value) { current = value; },
                processEvent(event) { return current ? event.type : options.type; }
            };
        }, last = () => 'last';
        const filter = createFilter({ type: 'default' });
        filter.setup({ enabled: true });
        console.log(first() + ':' + filter.processEvent({ type: 'custom' }) + ':' + last());
        "#,
        &["first:custom:last"],
    );
}

#[test]
fn test_super_constructor_uses_its_lexical_scope() {
    assert_result_complete(
        r#"
        function helper(left, right) { return left + right; }
        class Base {
            constructor(options) { this.value = helper('base', ' scope'); }
        }
        class Derived extends Base {
            constructor(options) {
                var helper = options;
                super(options);
            }
        }
        console.log(new Derived({}).value);
        "#,
        &["base scope"],
    );
}

#[test]
fn test_var_binding_is_hoisted_before_its_initializer() {
    assert_result_complete(
        r#"
        function n() { return 'outer'; }
        function makeValue(options) {
            const result = (n = options, { value: n.value });
            var n;
            return result.value;
        }
        console.log(makeValue({ value: 'local' }));
        console.log(typeof n);
        console.log(n());
        "#,
        &["local", "function", "outer"],
    );
}

#[test]
fn test_missing_function_arguments_shadow_outer_bindings() {
    assert_result_complete(
        r#"
        function t() { return 'outer'; }
        function platform(e, t) {
            t = t || 'Win32';
            return t.indexOf('Win32');
        }
        console.log(platform());
        console.log(t());
        "#,
        &["0", "outer"],
    );
}

#[test]
fn test_variable_declaration_ternary_preserves_following_pattern() {
    assert_result_complete(
        r#"
        const first = true ? 'a' : 'b', second = false ? first : 'c',
            { value, ...rest } = { value: 'ready', extra: 'kept' };
        console.log(first + ':' + second + ':' + value + ':' + rest.extra);
        "#,
        &["a:c:ready:kept"],
    );
}

#[test]
fn test_class_method_supports_mixed_destructuring_declarators() {
    assert_result_complete(
        r#"
        class Scope {
            getScopeData() { return { tags: 'ready', conversationId: 'kept' }; }
            update(input) {
                const first = typeof input === 'function' ? input(this) : input,
                    second = true ? first : input,
                    {
                        tags, attributes, extra, user, contexts, level,
                        fingerprint = [], propagationContext, conversationId
                    } = second || {};
                return tags + ':' + fingerprint.length + ':' + conversationId;
            }
        }
        console.log(new Scope().update({ tags: 'ready', conversationId: 'kept' }));
        "#,
        &["ready:0:kept"],
    );
}

assert_result_fn!(
    test_compile_integration,
    r#"
    function greet(){
        console.log("hello world");
    }
    greet()
    "#,
    "hello world"
);

assert_result_fn!(
    test_function_closure_retains_captured_state,
    r#"
    function makeCounter(start) {
        let count = start;
        return function(step) {
            count += step;
            return count;
        };
    }
    let counter = makeCounter(3);
    console.log(counter(2));
    console.log(counter(4));
    "#,
    "5",
    "9"
);

assert_result_fn!(
    test_function_return_from_loop,
    r#"
    function firstEvenAfterZero(limit) {
        let i = 0;
        while (i < limit) {
            i++;
            if (i > 0 && i % 2 === 0) {
                return i;
            }
        }
        return -1;
    }
    console.log(firstEvenAfterZero(10));
    console.log(firstEvenAfterZero(1));
    "#,
    "2",
    "-1"
);

assert_result_fn!(
    test_compile_integration2,
    r#"
    let a = {
        a: 5,
        yes: "wow",
    }
    a[{v: 6}] = {haha: 'o'}
    console.log(a);
    "#,
    "{ a: 5, yes: 'wow', { v: 6 }: { haha: 'o' } }"
);

assert_result_fn!(
    test_compile_proto_class,
    r#"
    function Animal(name) {
        this.name = name;
    }
    Animal.prototype.speak = function() {
        return this.name + " makes a noise.";
    };
    function Cat(lives) {
        Animal.call(this, "Cat")
        this.lives = lives;
    }
    Cat.prototype = Object.create(Animal.prototype);
    Cat.prototype.constructor = Cat;
    Cat.prototype.die = function() {
        this.lives--;
    };

    const dog = new Animal("Dog");
    console.log(dog.speak());
    console.log(dog.lives);
    const cat = new Cat(9);
    console.log(cat.speak());
    console.log(cat.lives);
    cat.die();
    console.log(cat.lives);
    "#,
    "Dog makes a noise.",
    "undefined",
    "Cat makes a noise.",
    "9",
    "8"
);

assert_result_fn!(
    test_compile_class,
    r#"
    class Animal {
        constructor(name) {
            this.name = name;
        }

        speak() {
            return `${this.name} makes a noise.`;
        }
    }

    class Cat extends Animal {
        constructor(lives) {
            super("Cat")
            this.lives = lives;
        }

        die() {
            this.lives--;
        }
    }

    const dog = new Animal("Dog");
    console.log(dog.speak());
    console.log(dog.lives);
    const cat = new Cat(9);
    console.log(cat.speak());
    console.log(cat.lives);
    cat.die();
    console.log(cat.lives);
    "#,
    "Dog makes a noise.",
    "undefined",
    "Cat makes a noise.",
    "9",
    "8"
);

assert_result_fn!(
    test_compile_loops,
    r#"
    for(var i = 0;i < 5;i++) {
        console.log("for %d", i);
    }
    while(i < 10) {
        console.log("while %d", i);
        i++
    }
    ['a', 'wow'].forEach(elem => console.log("elem: %s", elem))
    "#,
    "for 0",
    "for 1",
    "for 2",
    "for 3",
    "for 4",
    "while 5",
    "while 6",
    "while 7",
    "while 8",
    "while 9",
    "elem: a",
    "elem: wow"
);

assert_result_fn!(
    test_compile_do_while,
    r#"
    let runs = 0;
    do {
        runs++;
    } while (false);
    console.log(runs);
    "#,
    "1"
);

assert_result_fn!(
    test_compile_loop_break_and_continue,
    r#"
    for (let i = 0; i < 6; i++) {
        if (i === 1) continue;
        if (i === 4) break;
        console.log(i);
    }

    let i = 0;
    while (i < 4) {
        i++;
        if (i === 2) continue;
        console.log(i);
    }
    "#,
    "0",
    "2",
    "3",
    "1",
    "3",
    "4"
);

assert_result_fn!(
    test_compile_nested_loop_break_only_exits_inner_loop,
    r#"
    for (let i = 0; i < 2; i++) {
        for (let j = 0; j < 3; j++) {
            if (j === 1) break;
            console.log(i + ":" + j);
        }
        console.log("outer:" + i);
    }
    "#,
    "0:0",
    "outer:0",
    "1:0",
    "outer:1"
);

assert_result_fn!(
    test_compile_for_in,
    r#"
    var object = {a: 1, b: 2};
    for (var key in object) {
        console.log(key + ":" + object[key]);
    }
    for (var index in [10, 20]) {
        console.log(index);
    }
    for (var key in Array.prototype.at) {
        console.log("unexpected:" + key);
    }
    console.log("done");
    "#,
    "a:1",
    "b:2",
    "0",
    "1",
    "done"
);

assert_result_fn!(
    test_compile_for_in_function_prototype,
    r#"
    function __func() {}
    for (var key in __func.prototype) {
        console.log(key);
    }
    "#,
);

assert_result_fn!(
    test_array_index_of_object_identity,
    r#"
    var obj1 = { toString: function() { return "false"; } };
    var obj2 = { toString: function() { return "false"; } };
    var obj3 = obj1;
    var a = new Array(false, undefined, 0, false, null,
        { toString: function() { return "false"; } },
        "false", obj2, obj1, obj3);
    console.log(a.indexOf(obj3));
    "#,
    "8"
);

#[test]
fn test_array_is_array_checks_array_prototype() {
    assert_result_complete(
        "console.log(Array.isArray([])); console.log(Array.isArray({ length: 0 })); console.log(Array.isArray('x'));",
        &["true", "false", "false"],
    );
}

assert_result_fn!(
    test_array_prototype_methods,
    r#"
    let values = [1, 2, 3];
    console.log(values.at(-1));
    console.log(values.join("-"));
    console.log(values.includes(2));
    console.log(values.indexOf(2));
    console.log(values.lastIndexOf(2));
    function double(value) { return value * 2; }
    console.log(values.map(double).join(","));
    console.log(values.filter(value => value > 1).join(","));
    console.log(values.every(value => value > 0));
    console.log(values.some(value => value === 3));
    console.log(values.findLast(value => value > 1));
    console.log(values.findLastIndex(value => value > 1));
    console.log(values.reduceRight((left, right) => left - right));
    console.log([1, [2, [3]]].flat(2).join(","));
    console.log([1, 2].flatMap(value => [value, value]).join(","));
    console.log(values.copyWithin(0, 1).join(","));
    console.log(values.fill(0, 1).join(","));
    console.log(values.shift());
    console.log(values.join(","));
    "#,
    "3",
    "1-2-3",
    "true",
    "1",
    "1",
    "2,4,6",
    "2,3",
    "true",
    "true",
    "3",
    "2",
    "0",
    "1,2,3",
    "1,1,2,2",
    "2,3,3",
    "2,0,0",
    "2",
    "0,0"
);

assert_result_fn!(
    test_array_concat_and_slice,
    r#"
    const values = [1, 2].concat(3, [4, 5]);
    console.log(values.join(","));
    console.log(values.slice(1, -1).join(","));
    "#,
    "1,2,3,4,5",
    "2,3,4"
);

assert_result_fn!(
    test_array_reduce_empty_with_initial_value_and_this_arg,
    r#"
    const initial = { count: 0 };
    const reduced = [].reduce((accumulator) => accumulator, initial);
    console.log(reduced === initial);
    console.log(reduced.count);

    const context = { minimum: 5 };
    let calls = 0;
    console.log([3, 5, 7].some(function(value) {
        calls++;
        return value >= this.minimum;
    }, context));
    console.log([3, 5, 7].every(function(value) {
        return value >= this.minimum;
    }, context));
    console.log(calls);
    "#,
    "true",
    "0",
    "true",
    "false",
    "2"
);
#[test]
fn test_math_random_returns_value_in_unit_interval() {
    assert_result_complete(
        "const random = Math.random(); console.log(random >= 0 && random < 1);",
        &["true"],
    );
}

assert_result_fn!(
    test_array_reverse,
    r#"
    const values = [10, 20, 30];
    console.log(values.reverse() === values);
    console.log(values.join(","));
    "#,
    "true",
    "30,20,10"
);

assert_result_fn!(
    test_number_and_math_builtins,
    r#"
    console.log(Math.abs(-4));
    console.log(Math.floor(2.9));
    console.log(Math.ceil(3.1));
    console.log(Math.round(2.5));
    console.log(Math.pow(2, 5));
    console.log(Math.sqrt(81));
    console.log(Math.PI > 3);
    console.log(Number.MAX_SAFE_INTEGER);
    console.log(Number.isNaN(NaN));
    console.log(Number.isFinite(5));
    console.log(Number.isInteger(5));
    console.log(Object.prototype.hasOwnProperty.call(parseInt, "prototype"));
    console.log(Object.prototype.hasOwnProperty.call(parseFloat, "prototype"));
    console.log(Object.prototype.hasOwnProperty.call(encodeURI, "prototype"));
    console.log(Object.prototype.hasOwnProperty.call(JSON.parse, "prototype"));
    console.log(Object.prototype.hasOwnProperty.call(Promise.resolve, "prototype"));
    console.log(Object.prototype.hasOwnProperty.call(Object.defineProperty, "prototype"));
    console.log(parseInt("42px", 10));
    console.log(parseInt("101", 2));
    console.log(parseFloat("3.5seconds"));
    "#,
    "4",
    "2",
    "4",
    "3",
    "32",
    "9",
    "true",
    "9007199254740991",
    "true",
    "true",
    "true",
    "false",
    "false",
    "false",
    "false",
    "false",
    "false",
    "42",
    "5",
    "3.5"
);

#[test]
fn test_object_define_property_data_descriptors() {
    assert_result_complete(
        r#"
    const target = {};
    Object.defineProperty(target, "visible", {
        value: "yes", enumerable: true, writable: true, configurable: true
    });
    Object.defineProperty(target, "visible", { value: "still visible" });
    Object.defineProperty(target, "hidden", { value: "no" });
    console.log(target.visible);
    console.log(target.hidden);
    console.log(target.propertyIsEnumerable("visible"));
    console.log(target.propertyIsEnumerable("hidden"));
    console.log(Object.getOwnPropertyDescriptor(target, "visible").enumerable);
    console.log(Object.getOwnPropertyDescriptor(target, "visible").writable);
    console.log(Object.getOwnPropertyDescriptor(target, "visible").configurable);
    console.log(Object.getOwnPropertyDescriptor(target, "hidden").writable);
    console.log(Object.getOwnPropertyDescriptor(target, "hidden").configurable);
    console.log(Object.getOwnPropertyDescriptor(Math, "ceil").enumerable);
    console.log(Object.prototype.propertyIsEnumerable.call(Object, "prototype"));
    console.log(Object.prototype.propertyIsEnumerable("propertyIsEnumerable"));
    "#,
        &[
            "still visible",
            "no",
            "true",
            "false",
            "true",
            "true",
            "true",
            "false",
            "false",
            "false",
            "false",
            "false",
        ],
    );
}

#[test]
fn test_object_define_property_accessor_descriptors() {
    assert_result_complete(
        r#"
    const target = { value: "before" };
    Object.defineProperty(target, "alias", {
        enumerable: true,
        get: function() { return this.value; },
        set: function(next) { this.value = next; }
    });
    console.log(target.alias);
    target.alias = "after";
    console.log(target.alias);
    const descriptor = Object.getOwnPropertyDescriptor(target, "alias");
    console.log(typeof descriptor.get);
    console.log(typeof descriptor.set);
    console.log(descriptor.enumerable);
    console.log(descriptor.configurable);
    "#,
        &["before", "after", "function", "function", "true", "false"],
    );
}

#[test]
fn test_object_literal_getter_and_setter_descriptors() {
    assert_result_complete(
        r#"
        const target = {
            value: 'before',
            get alias() { return this.value; },
            set alias(next) { this.value = next; }
        };
        console.log(target.alias);
        target.alias = 'after';
        console.log(target.alias);
        "#,
        &["before", "after"],
    );
}

assert_result_fn!(
    test_synchronous_promise_chains_and_rejection,
    r#"
    Promise.resolve(2)
        .then(value => Promise.resolve(value + 3))
        .then(value => console.log(value));
    Promise.reject("failed")
        .then(() => console.log("unexpected"))
        .catch(error => console.log(error));
    Promise.resolve(1)
        .then(() => { throw "handler failed"; })
        .catch(error => console.log(error));
    console.log(JSON.stringify(Promise.resolve(2)));
    "#,
    "5",
    "failed",
    "handler failed",
    "{}"
);

assert_result_fn!(
    test_regex_global_test_updates_last_index,
    r#"
    const regex = /test/g;
    console.log(regex.lastIndex);
    console.log(regex.test("testtest"));
    console.log(regex.lastIndex);
    console.log(regex.test("testtest"));
    console.log(regex.lastIndex);
    console.log(regex.test("testtest"));
    console.log(regex.lastIndex);
    "#,
    "0",
    "true",
    "4",
    "true",
    "8",
    "false",
    "0"
);

assert_result_fn!(
    test_for_in_includes_enumerable_prototype_properties,
    r#"
    const prototype = { inherited: 1 };
    const object = Object.create(prototype);
    object.own = 2;
    const keys = [];
    for (const key in object) {
        keys.push(key);
    }
    console.log(keys.join(","));
    "#,
    "own,inherited"
);

assert_result_fn!(
    test_for_in_shadowed_inherited_property_is_not_repeated,
    r#"
    const prototype = { name: "prototype", inherited: true };
    const object = Object.create(prototype);
    object.name = "own";
    const keys = [];
    for (const key in object) {
        keys.push(key);
    }
    console.log(keys.join(","));
    console.log(Object.prototype.hasOwnProperty.call(object, "name"));
    console.log(Object.prototype.hasOwnProperty.call(object, "inherited"));
    "#,
    "name,inherited",
    "true",
    "false"
);

assert_result_fn!(
    test_symbol_identity_and_type,
    r#"
    const first = Symbol("tag");
    const second = Symbol("tag");
    console.log(typeof first);
    console.log(first === first);
    console.log(first === second);
    "#,
    "symbol",
    "true",
    "false"
);

assert_result_fn!(
    test_bigint_arithmetic_and_comparison,
    r#"
    console.log(123n + 7n);
    console.log(7n * 6n);
    console.log(9n - 12n);
    console.log(3n < 4n);
    console.log(typeof (2n + 3n));
    "#,
    "130",
    "42",
    "-3",
    "true",
    "number"
);

assert_result_fn!(
    test_regex_exec_capture_groups_and_index,
    r#"
    const match = /([a-z]+)([0-9]+)/.exec("id=abc42");
    console.log(match[0]);
    console.log(match[1]);
    console.log(match[2]);
    console.log(match.index);
    console.log(match.input);
    "#,
    "abc42",
    "abc",
    "42",
    "3",
    "id=abc42"
);

assert_result_fn!(
    test_template_interpolation_evaluates_expressions_in_order,
    r#"
    let count = 0;
    const message = `first:${count++}, second:${count}, sum:${2 + 3}`;
    console.log(message);
    console.log(count);
    "#,
    "first:0, second:1, sum:5",
    "1"
);

assert_result_fn!(
    test_labelled_break_exits_its_block,
    r#"
    let result = "start";
    finish: {
        result = result + "-before";
        break finish;
        result = result + "-skipped";
    }
    console.log(result);
    "#,
    "start-before"
);

assert_result_fn!(
    test_function_this_binding_and_arrow_capture,
    r#"
    const receiver = {
        value: "receiver",
        makeArrow: function() {
            return () => this.value;
        }
    };
    const arrow = receiver.makeArrow();
    console.log(arrow.call({ value: "other" }));
    "#,
    "receiver"
);

assert_result_fn!(
    test_unary_and_increment_operators,
    r#"
    let count = 5;
    console.log(count++);
    console.log(++count);
    console.log(count--);
    console.log(--count);
    console.log(!0);
    console.log(-5);
    console.log(17 % 5);
    "#,
    "5",
    "7",
    "7",
    "5",
    "true",
    "-5",
    "2"
);

assert_result_fn!(
    test_if_else_if_evaluates_conditions_in_order,
    r#"
    let checks = 0;
    function check(value) {
        checks++;
        return value;
    }
    if (check(false)) {
        console.log("first");
    } else if (check(1)) {
        console.log("second");
    } else {
        console.log("fallback");
    }
    console.log(checks);
    "#,
    "second",
    "2"
);

assert_result_fn!(
    test_compile_iterator_array,
    r#"
    for (message of [5, 'allo', {a: true}]) {
        console.log(message);
    }
    "#,
    "5",
    "allo",
    "{ a: true }"
);

assert_result_fn!(
    test_compile_iterator_generator,
    r#"
    function* t1(){
        for (message of [5, 'allo', {a: true}]) {
            yield message;
        }
    }
    for (message of t1()) {
        console.log(message);
    }
    "#,
    "5",
    "allo",
    "{ a: true }"
);

assert_result_fn!(
    test_compile_iterator_multiple_generator,
    r#"
    function* t1() {
        yield 'a';
        yield 'b';
    }

    function* t2() {
        for (let i = 0; i < 3; i++) {
            for (const letter of t1()) {
                yield `${i}:${letter}`;
            }
        }
    }

    for (message of t2()) {
        console.log(message);
    }
    "#,
    "0:a",
    "0:b",
    "1:a",
    "1:b",
    "2:a",
    "2:b"
);

assert_result_fn!(
    test_order_of_operation,
    r#"
    console.log(5/8+7*9);
    console.log(5-8*7+9);
    console.log((5-8)*(7+9));
    console.log(5-(8*7+9));
    console.log((5-8*7)+9);
    "#,
    "63.625",
    "-42",
    "-48",
    "-60",
    "-42"
);

assert_result_fn!(
    test_recursive,
    r#"
    // Objet global (const : la référence ne change pas, mais son contenu oui)
    const globalState = {
        compteur: 0,
        historique: [],
        stats: {
            appels: 0
        }
    };

    // Fonction récursive
    function traitement(obj, profondeur) {
        globalState.stats.appels++;

        // Lecture
        console.log(`Entrée profondeur ${profondeur}, valeur = ${obj.valeur}`);

        // Modification
        obj.valeur += profondeur;
        globalState.compteur += profondeur;
        globalState.historique.push(obj.valeur);

        // Boucle qui modifie également l'objet
        for (let i = 0; i < 3; i++) {
            obj.valeur += i;
            globalState.compteur += i;
        }

        // Cas récursif
        if (profondeur > 0) {
            const objetLocal = {
                valeur: obj.valeur * 2
            };

            traitement(objetLocal, profondeur - 1);

            // Vérifie que le parent peut encore être modifié après le retour
            obj.valeur += objetLocal.valeur;
        }

        console.log(`Sortie profondeur ${profondeur}, valeur = ${obj.valeur}`);
    }

    // Objet initial
    let objet = {
        valeur: 1
    };

    // Boucle principale
    for (let i = 1; i <= 3; i++) {
        console.log(`\n===== Itération ${i} =====`);
        traitement(objet, 2);
        objet.valeur += 1;
    }

    // Vérifications finales
    console.log("\n===== Résultat =====");
    console.log("Objet final :", objet);
    console.log("État global :", globalState);
    "#,
    "",
    "===== Itération 1 =====",
    "Entrée profondeur 2, valeur = 1",
    "Entrée profondeur 1, valeur = 12",
    "Entrée profondeur 0, valeur = 32",
    "Sortie profondeur 0, valeur = 35",
    "Sortie profondeur 1, valeur = 51",
    "Sortie profondeur 2, valeur = 57",
    "",
    "===== Itération 2 =====",
    "Entrée profondeur 2, valeur = 58",
    "Entrée profondeur 1, valeur = 126",
    "Entrée profondeur 0, valeur = 260",
    "Sortie profondeur 0, valeur = 263",
    "Sortie profondeur 1, valeur = 393",
    "Sortie profondeur 2, valeur = 456",
    "",
    "===== Itération 3 =====",
    "Entrée profondeur 2, valeur = 457",
    "Entrée profondeur 1, valeur = 924",
    "Entrée profondeur 0, valeur = 1856",
    "Sortie profondeur 0, valeur = 1859",
    "Sortie profondeur 1, valeur = 2787",
    "Sortie profondeur 2, valeur = 3249",
    "",
    "===== Résultat =====",
    "Objet final : { valeur: 3250 }",
    "État global : { compteur: 36, historique: [3, 13, 32, 60, 127, 260, 459, 925, 1856], stats: { appels: 9 } }"
);

assert_result_fn!(
    test_recursive_generator,
    r#"
    // Objet global (const : la référence ne change pas, mais son contenu oui)
    const globalState = {
        compteur: 0,
        historique: [],
        stats: {
            appels: 0
        }
    };

    // Fonction récursive
    function* traitement(obj, profondeur) {
        globalState.stats.appels++;

        // Lecture
        console.log(`Entrée profondeur ${profondeur}, valeur = ${obj.valeur}`);

        // Modification
        obj.valeur += profondeur;
        globalState.compteur += profondeur;
        globalState.historique.push(obj.valeur);

        // Boucle qui modifie également l'objet
        for (let i = 0; i < 3; i++) {
            obj.valeur += i;
            globalState.compteur += i;
        }

        // Cas récursif
        if (profondeur > 0) {
            const objetLocal = {
                valeur: obj.valeur * 2
            };

            yield [obj.valeur, objetLocal.valeur]
            for (let i of traitement(objetLocal, profondeur - 1)) {
                yield i
            }
            yield [obj.valeur, objetLocal.valeur]

            // Vérifie que le parent peut encore être modifié après le retour
            obj.valeur += objetLocal.valeur;
        }

        console.log(`Sortie profondeur ${profondeur}, valeur = ${obj.valeur}`);
    }

    // Objet initial
    let objet = {
        valeur: 1
    };

    // Boucle principale
    for (let i = 1; i <= 3; i++) {
        console.log(`\n===== Itération ${i} =====`);
        for (let k of traitement(objet, 2)){
            console.log(`Yield obj=${k[0]}, local=${k[1]}`);
        }
        objet.valeur += 1;
    }

    // Vérifications finales
    console.log("\n===== Résultat =====");
    console.log("Objet final :", objet);
    console.log("État global :", globalState);
    "#,
    "",
    "===== Itération 1 =====",
    "Entrée profondeur 2, valeur = 1",
    "Yield obj=6, local=12",
    "Entrée profondeur 1, valeur = 12",
    "Yield obj=16, local=32",
    "Entrée profondeur 0, valeur = 32",
    "Sortie profondeur 0, valeur = 35",
    "Yield obj=16, local=35",
    "Sortie profondeur 1, valeur = 51",
    "Yield obj=6, local=51",
    "Sortie profondeur 2, valeur = 57",
    "",
    "===== Itération 2 =====",
    "Entrée profondeur 2, valeur = 58",
    "Yield obj=63, local=126",
    "Entrée profondeur 1, valeur = 126",
    "Yield obj=130, local=260",
    "Entrée profondeur 0, valeur = 260",
    "Sortie profondeur 0, valeur = 263",
    "Yield obj=130, local=263",
    "Sortie profondeur 1, valeur = 393",
    "Yield obj=63, local=393",
    "Sortie profondeur 2, valeur = 456",
    "",
    "===== Itération 3 =====",
    "Entrée profondeur 2, valeur = 457",
    "Yield obj=462, local=924",
    "Entrée profondeur 1, valeur = 924",
    "Yield obj=928, local=1856",
    "Entrée profondeur 0, valeur = 1856",
    "Sortie profondeur 0, valeur = 1859",
    "Yield obj=928, local=1859",
    "Sortie profondeur 1, valeur = 2787",
    "Yield obj=462, local=2787",
    "Sortie profondeur 2, valeur = 3249",
    "",
    "===== Résultat =====",
    "Objet final : { valeur: 3250 }",
    "État global : { compteur: 36, historique: [3, 13, 32, 60, 127, 260, 459, 925, 1856], stats: { appels: 9 } }"
);

assert_result_fn!(
    test_typeof,
    r#"
    console.log("=== Primitive values ===");
    console.log(typeof undefined);
    console.log(typeof null);
    console.log(typeof true);
    console.log(typeof false);
    console.log(typeof 0);
    console.log(typeof -42);
    console.log(typeof 3.14);
    console.log(typeof NaN);
    console.log(typeof Infinity);
    console.log(typeof 123n);
    console.log(typeof "");
    console.log(typeof "hello");
    console.log(typeof Symbol());
    console.log(typeof Symbol("test"));

    console.log("=== Objects ===");
    console.log(typeof {});
    console.log(typeof { a: 1 });
    console.log(typeof []);
    console.log(typeof [1, 2, 3]);
    console.log(typeof new Object());
    console.log(typeof new Array());
    console.log(typeof /abc/);

    console.log("=== Functions ===");
    console.log(typeof function () {});
    console.log(typeof (() => {}));
    console.log(typeof class Test {});
    console.log(typeof Object);
    console.log(typeof Array);
    console.log(typeof console.log);

    console.log("=== Special expressions ===");

    let x;
    console.log(typeof x);

    let y = null;
    console.log(typeof y);

    console.log(typeof (1 + 2));
    console.log(typeof ("a" + "b"));
    console.log(typeof (1 < 2));
    console.log(typeof ({}));
    console.log(typeof (() => 42));

    console.log("=== Missing property ===");
    const obj = {};
    console.log(typeof obj.missing);

    console.log("=== Nested values ===");
    const nested = {
        number: 1,
        string: "abc",
        bool: true,
        array: [],
        object: {},
        func() {},
        value: null,
    };

    console.log(typeof nested.number);
    console.log(typeof nested.string);
    console.log(typeof nested.bool);
    console.log(typeof nested.array);
    console.log(typeof nested.object);
    console.log(typeof nested.func);
    console.log(typeof nested.value);

    console.log("=== typeof never throws ===");
    console.log(typeof nonexistentVariable);
    "#,
    "=== Primitive values ===",
    "undefined",
    "object",
    "boolean",
    "boolean",
    "number",
    "number",
    "number",
    "number",
    "number",
    "number",
    "string",
    "string",
    "symbol",
    "symbol",
    "=== Objects ===",
    "object",
    "object",
    "object",
    "object",
    "object",
    "object",
    "object",
    "=== Functions ===",
    "function",
    "function",
    "function",
    "function",
    "function",
    "function",
    "=== Special expressions ===",
    "undefined",
    "object",
    "number",
    "string",
    "boolean",
    "object",
    "function",
    "=== Missing property ===",
    "undefined",
    "=== Nested values ===",
    "number",
    "string",
    "boolean",
    "object",
    "object",
    "function",
    "object",
    "=== typeof never throws ===",
    "undefined"
);

assert_result_fn!(
    test_conditional_operator,
    r#"
    // Basic booleans
    console.log(true ? "yes" : "no");           // yes
    console.log(false ? "yes" : "no");          // no

    // Numbers
    console.log(1 ? "truthy" : "falsy");        // truthy
    console.log(0 ? "truthy" : "falsy");        // falsy
    console.log(-1 ? "truthy" : "falsy");       // truthy

    // Strings
    console.log("" ? "truthy" : "falsy");       // falsy
    console.log("hello" ? "truthy" : "falsy");  // truthy

    // null / undefined
    console.log(null ? "truthy" : "falsy");     // falsy
    console.log(undefined ? "truthy" : "falsy");// falsy

    // NaN
    console.log(NaN ? "truthy" : "falsy");      // falsy

    // Objects and arrays
    console.log({} ? "truthy" : "falsy");       // truthy
    console.log([] ? "truthy" : "falsy");       // truthy

    // Variables
    let x = 5;
    console.log(x > 3 ? "big" : "small");       // big

    x = 2;
    console.log(x > 3 ? "big" : "small");       // small

    // Expressions
    console.log((2 + 3) === 5 ? 100 : 200);     // 100
    console.log((2 * 3) === 5 ? 100 : 200);     // 200

    // Nested ternary
    console.log(
        5 > 10
            ? "greater"
            : 5 === 10
                ? "equal"
                : "less"
    ); // less

    console.log(
        10 > 5
            ? "greater"
            : 10 === 5
                ? "equal"
                : "less"
    ); // greater

    // Ternary returning different types
    console.log(true ? 42 : "no");              // 42
    console.log(false ? 42 : "no");             // no

    // Objects returned
    console.log((true ? { a: 1 } : { a: 2 }).a);    // 1
    console.log((false ? { a: 1 } : { a: 2 }).a);   // 2

    // Arrays returned
    console.log((true ? [1,2] : [3,4])[1]);     // 2
    console.log((false ? [1,2] : [3,4])[0]);    // 3

    // Function calls
    function f() { return "F"; }
    function g() { return "G"; }

    console.log(true ? f() : g());              // F
    console.log(false ? f() : g());             // G

    // Side effects (only one branch should execute)
    let count = 0;

    function inc() {
        count++;
        return count;
    }

    console.log(true ? inc() : inc() + 100);    // 1
    console.log(count);                         // 1

    console.log(false ? inc() : inc() + 100);   // 102
    console.log(count);                         // 2

    // Assignment
    let y;
    y = true ? 10 : 20;
    console.log(y);                             // 10

    y = false ? 10 : 20;
    console.log(y);                             // 20

    // Chained
    let score = 75;
    console.log(
        score >= 90 ? "A"
        : score >= 80 ? "B"
        : score >= 70 ? "C"
        : score >= 60 ? "D"
        : "F"
    ); // C

    // Precedence
    console.log(1 + (true ? 2 : 3));            // 3
    console.log((true ? 2 : 3) * 5);            // 10

    // Logical operators with ternary
    console.log((true && false) ? 1 : 2);       // 2
    console.log((true || false) ? 1 : 2);       // 1

    // Conditional expression as function argument
    function identity(v) {
        return v;
    }

    console.log(identity(true ? "left" : "right"));   // left
    console.log(identity(false ? "left" : "right"));  // right
    "#,
    "yes",
    "no",
    "truthy",
    "falsy",
    "truthy",
    "falsy",
    "truthy",
    "falsy",
    "falsy",
    "falsy",
    "truthy",
    "truthy",
    "big",
    "small",
    "100",
    "200",
    "less",
    "greater",
    "42",
    "no",
    "1",
    "2",
    "2",
    "3",
    "F",
    "G",
    "1",
    "1",
    "102",
    "2",
    "10",
    "20",
    "C",
    "3",
    "10",
    "2",
    "1",
    "left",
    "right"
);

assert_result_fn!(
    test_commas,
    "let a=5;while(a>0)console.log(a),a--,console.log(a);if(a>0)console.log('in');else console.log('out');for(let b=0;a++,b<2;b++,a--)console.log(a),console.log(b)",
    "5",
    "4",
    "4",
    "3",
    "3",
    "2",
    "2",
    "1",
    "1",
    "0",
    "out",
    "1",
    "0",
    "1",
    "1"
);

assert_result_fn!(
    test_comma_operator_basic,
    r#"
    let x = (1, 2, 3);
    console.log(x);
    "#,
    "3"
);

assert_result_fn!(
    test_comma_operator_in_expressions,
    r#"
    let a = 1;
    let b = (a++, a + 3, a * 10);
    console.log(a);
    console.log(b);
    "#,
    "2",
    "20"
);

assert_result_fn!(
    test_comma_operator_in_return_preserves_last_value,
    r#"
    function getAttributionData() {
        var result = {};
        var experiment = null;
        return experiment && (result = Object.assign(result, experiment)), result;
    }
    console.log(Object.keys(getAttributionData()).length);
    "#,
    "0"
);

assert_result_fn!(
    test_function_returns_local_object,
    r#"
    function getValue() {
        var result = { ready: true };
        return result;
    }
    console.log(getValue() === undefined);
    "#,
    "false"
);

assert_result_fn!(
    test_comma_operator_in_for_loop,
    r#"
    for (let i = 0, j = 5; i < 3; i++, j--) {
        console.log(i + j);
    }
    "#,
    "5",
    "5",
    "5"
);

assert_result_fn!(
    test_function_declaration_before_parenthesized_assignment,
    r#"
    let target = {};
    function foo() {}
    (target.value = 1, target).answer = 42;
    console.log(target.answer);
    "#,
    "42"
);

assert_result_fn!(
    test_function_declaration_after_unterminated_var_declaration,
    r#"
    var value = 0
    function updateValue() {
        value = 1;
    }
    updateValue();
    console.log(value);
    "#,
    "1"
);

assert_result_fn!(
    test_in_operator_checks_prototype_chain,
    r#"
    let prototype = {inherited: 1};
    let object = Object.create(prototype);
    object.own = 2;
    console.log("own" in object);
    console.log("inherited" in object);
    console.log("missing" in object);
    console.log("0" in [1]);
    function Robin() { this.name = "robin"; }
    Robin.prototype = prototype;
    let robin = new Robin();
    console.log("inherited" in robin);
    console.log(robin.hasOwnProperty("inherited"));
    "#,
    "true",
    "true",
    "false",
    "true",
    "true",
    "false"
);

assert_result_fn!(
    test_unicode_regexp_rejects_identity_escape_of_nul,
    r#"
    let threw = false;
    try {
        RegExp("\\" + String.fromCharCode(0), "u");
    } catch (error) {
        threw = error instanceof SyntaxError;
    }
    console.log(threw);
    "#,
    "true"
);

assert_result_fn!(
    test_string_from_char_code_and_primitive_access,
    r#"
    console.log(String.fromCharCode(65, 66));
    console.log("0123456789ABCDEF"[10]);
    console.log("abc".length);
    console.log(new String("hello").indexOf("e"));
    "#,
    "AB",
    "A",
    "3",
    "1"
);

assert_result_fn!(
    test_uri_encoders_and_decoders,
    r#"
    console.log(encodeURI("a b/") === "a%20b/");
    console.log(encodeURIComponent("a b/") === "a%20b%2F");
    console.log(decodeURI("a%20b%2F") === "a b%2F");
    console.log(decodeURIComponent("a%20b%2F") === "a b/");
    try {
        decodeURIComponent("%");
    } catch (error) {
        console.log(error instanceof URIError);
    }
    let unpaired = String.fromCharCode(0xD800);
    console.log(unpaired.length === 1);
    console.log(unpaired[0] === 0xD800);
    "#,
    "true",
    "true",
    "true",
    "true",
    "true",
    "true",
    "true"
);

assert_result_fn!(
    test_unsigned_right_shift_and_bitwise_and,
    r#"
    var value = 192;
    value >>>= 4;
    console.log(value);
    console.log(15 & 5);
    "#,
    "12",
    "5"
);

assert_result_fn!(
    test_edge_case_automatic_semi_insertion,
    r#"
    let x = 
    5
    +
    5
    console.log(x);
    "#,
    "10"
);

assert_result_fn!(
    test_edge_case_division_by_zero,
    r#"
    console.log(1 / 0);
    console.log(-1 / 0);
    console.log(0 / 0);
    "#,
    "Infinity",
    "-Infinity",
    "NaN"
);

assert_result_fn!(
    test_edge_case_type_coercion,
    r#"
    console.log("5" + 3);
    console.log("5" - 3);
    console.log(true + true);
    //console.log([] + {});
    "#,
    "53",
    "2",
    "2" //,"[object Object]"
);

assert_result_fn!(
    test_regex_constructor_and_literal,
    r#"
    console.log(typeof RegExp);
    var constructor = new RegExp("a+", "g");
    console.log(constructor.source);
    console.log(constructor.flags);
    console.log(constructor.test("xxaa"));
    console.log(constructor.lastIndex);
    console.log(constructor.toString());

    var literal = /\d+/;
    console.log(literal.test("abc123"));
    console.log(literal.exec("abc123")[0]);
    console.log(literal.toString());
    "#,
    "function",
    "a+",
    "g",
    "true",
    "4",
    "/a+/g",
    "true",
    "123",
    "/\\d+/"
);

assert_result_fn!(
    test_regexp_compile_metadata,
    r#"
    console.log(typeof RegExp.prototype.compile);
    console.log(RegExp.prototype.compile.name);
    console.log(RegExp.prototype.compile.length);
    let descriptor = Object.getOwnPropertyDescriptor(RegExp.prototype.compile, "length");
    console.log(descriptor.value);
    console.log(descriptor.writable);
    console.log(descriptor.enumerable);
    console.log(descriptor.configurable);
    "#,
    "function",
    "compile",
    "2",
    "2",
    "false",
    "false",
    "true"
);

assert_result_fn!(
    test_regexp_compile_reinitializes,
    r#"
    let re = /a/g;
    re.lastIndex = 4;
    let result = re.compile("b", "y");
    console.log(result === re);
    console.log(re.source);
    console.log(re.flags);
    console.log(re.lastIndex);
    console.log(re.test("b"));
    console.log(re.lastIndex);
    "#,
    "true",
    "b",
    "y",
    "0",
    "true",
    "1"
);

assert_result_fn!(
    test_regexp_compile_canonical_flags,
    r#"
    let re = /x/;
    re.compile("x", "ysimug");
    console.log(re.flags);
    "#,
    "gimsuy"
);

assert_result_fn!(
    test_regexp_compile_regexp_pattern,
    r#"
    let source = /a+/g;
    let target = /old/;
    console.log(target.compile(source) === target);
    console.log(target.source);
    console.log(target.flags);
    console.log(target.test("caa"));
    "#,
    "true",
    "a+",
    "g",
    "true"
);

assert_result_fn!(
    test_regexp_compile_preserves_state_on_error,
    r#"
    let re = /ok/g;
    re.lastIndex = 2;
    try {
        re.compile("[", "i");
    } catch (error) {
        console.log(typeof error);
    }
    console.log(re.source);
    console.log(re.flags);
    console.log(re.lastIndex);
    console.log(re.test("ok"));
    "#,
    "object",
    "ok",
    "g",
    "2",
    "false"
);

assert_result_fn!(
    test_object_primordial_methods,
    r#"
    console.log(Object.prototype.toString.call({}));
    console.log(Object.prototype.hasOwnProperty.call({a: 1}, "a"));
    console.log(Object.prototype.propertyIsEnumerable.call({a: 1}, "a"));
    let bound = Function.prototype.call.bind(Object.prototype.toString);
    console.log(bound({}));
    let values = [];
    let push = Function.prototype.call.bind(Array.prototype.push);
    console.log(push(values, "value"));
    let join = Function.prototype.call.bind(Array.prototype.join);
    console.log(join(values, ","));
    console.log(Object.getOwnPropertyNames({a: 1})[0]);
    "#,
    "[object Object]",
    "true",
    "true",
    "[object Object]",
    "1",
    "value",
    "a"
);

assert_result_fn!(
    test_object_to_string_regexp_tag,
    r#"
    console.log(Object.prototype.toString.call(/./));
    console.log(Object.prototype.toString.call(Object(/./)));
    console.log(Object.prototype.toString.call(new RegExp()));
    console.log(Object.prototype.toString.call("text"));
    console.log(Object.prototype.toString.call(1.5));
    console.log(Object.prototype.toString.call(true));
    console.log(Object.prototype.toString.call(1n));
    "#,
    "[object RegExp]",
    "[object RegExp]",
    "[object RegExp]",
    "[object String]",
    "[object Number]",
    "[object Boolean]",
    "[object BigInt]"
);

assert_result_fn!(
    test_object_get_own_property_names_starts_at_zero,
    r#"
    let names = Object.getOwnPropertyNames({prop1: 1001});
    console.log(names.hasOwnProperty(0));
    console.log(names[0]);
    "#,
    "true",
    "prop1"
);

assert_result_fn!(
    test_object_keys_returns_only_own_enumerable_string_properties,
    r#"
    let target = { visible: 1 };
    Object.defineProperty(target, "hidden", { value: 2, enumerable: false });
    console.log(Object.keys(target).join(","));
    "#,
    "visible"
);

assert_result_fn!(
    test_arrow_this_cannot_be_overridden,
    r#"
    let calls = 0;
    let usurper = {};
    [1].forEach(value => {
        calls++;
        console.log(this === usurper);
    }, usurper);
    console.log(calls);
    "#,
    "false",
    "1"
);

assert_result_fn!(
    test_function_arguments_binding,
    r#"
    function count(first) {
        return arguments.length;
    }
    console.log(count(1, 2, 3));
    "#,
    "3"
);

assert_result_fn!(
    test_logical_operators_short_circuit,
    r#"
    console.log(false && missing.value);
    console.log(true || missing.value);
    "#,
    "false",
    "true"
);

assert_result_fn!(
    test_regexp_compile_descriptor_values,
    r#"
    let desc = Object.getOwnPropertyDescriptor(RegExp.prototype.compile, "length");
    console.log(desc.value);
    console.log(desc.writable);
    console.log(desc.enumerable);
    console.log(desc.configurable);
    console.log(Object.prototype.hasOwnProperty.call(desc, "__proto__"));
    console.log(desc.value === RegExp.prototype.compile.length);
    "#,
    "2",
    "false",
    "false",
    "true",
    "false",
    "true"
);

assert_result_fn!(
    test_delete_operator,
    r#"
    let object = {a: 1};
    console.log(delete object.a);
    console.log(Object.prototype.hasOwnProperty.call(object, "a"));
    "#,
    "true",
    "false"
);
//TODO obj casting (remove temp string cast to number when subing)
