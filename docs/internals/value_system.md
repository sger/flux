# Value System

> Source: `src/runtime/value.rs` and `src/runtime/nanbox.rs`

The VM represents every runtime value with the `Value` enum. Native code doesn't use it: it has its
own representation in the C runtime (`runtime/c/`), described in
[`compiler_architecture.md`](compiler_architecture.md).

## Variants

| Variant | Holds |
|---|---|
| `Integer`, `Float`, `Boolean` | The number or boolean itself |
| `String(Rc<String>)` | A string |
| `Unit` | `()` |
| `None`, `Some(Rc<Value>)` | An option |
| `Left(Rc<Value>)`, `Right(Rc<Value>)` | An either |
| `EmptyList`, `Cons(Rc<ConsCell>)` | A list |
| `Array(Rc<Vec<Value>>)`, `Tuple(Rc<Vec<Value>>)` | An array or a tuple |
| `HashMap(Rc<HamtNode>)` | A map, as a persistent hash trie (`src/runtime/hamt.rs`) |
| `Adt(Rc<AdtValue>)`, `AdtUnit(Rc<String>)` | A value of a `data` type, with or without fields |
| `Function(Arc<CompiledFunction>)`, `Closure(Rc<Closure>)` | A function, and a function with its captured values |
| `Continuation(Rc<RefCell<Continuation>>)` | The rest of a computation, captured by `perform` |

A Flux program never sees the other four:

- `Uninit` fills a stack slot that has no value yet. Reading one is a VM bug.
- `ReturnValue` carries a value out of a function that returns early. The VM unwraps it.
- `HandlerDescriptor` and `PerformDescriptor` are constants the compiler makes for `handle` and
  `perform`.

## Memory

Every value on the heap is reference counted, so copying a `Value` costs the same whatever its size.
There is no garbage collector. Compiled functions use `Arc` instead of `Rc`, because worker threads
share them.

Values can't form cycles, which reference counting would never free: Flux has no mutation, so a value
can only point at values made before it.

An update can change a value in place when nothing else holds it. Aether decides where that is
allowed ([`aether.md`](aether.md)).

The VM's stack stores each value in 8 bytes. A float is stored as it is. Small integers,
booleans and pointers to everything else are packed into the unused bits of a floating-point NaN. The top of `nanbox.rs`
describes the bits.

## Methods

- **`type_name()`** gives the name that error messages use, such as `"Int"`, `"List"` or `"Map"`.
- **`is_truthy()`** is false for `false`, `None`, the empty list and `Uninit`, and true for
  everything else, `0` and `""` included.
- **`to_hash_key()`** returns a key for an integer, a boolean or a string, and `None` for anything
  else. Using another value as a map key is the runtime error `KEY_NOT_HASHABLE`.
- **`to_string_value()`** gives the text for string interpolation (`"#{expr}"`). A string on its
  own has no quotes there. Any other value reads as `Display` writes it, which quotes a string
  inside a constructor, a list or a tuple: `"#{Some("a")}"` is `Some("a")`.
