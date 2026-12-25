# Module graph

> Source: `src/syntax/module_graph/`

Before it compiles a program, Flux finds every module the program imports, directly or not, and works
out the order to compile them in. [`modules.md`](modules.md) describes modules as a Flux programmer
sees them. This page covers how the compiler builds the graph.

## The graph

- A node (`ModuleNode`) is one file. Its `ModuleId` is the file's absolute path with links resolved,
  so the same file reached by two paths is one module.
- An edge (`ImportEdge`) is one `import`. It keeps the position of the import, for error messages.

`ModuleGraph::build_with_prelude` starts from the entry file, parses each file it finds, and follows
the imports. A file's imports are sorted by `ModuleId`, so the same program always gives the same
order.

The result, `GraphBuildResult`, always holds whatever could be built, with the errors found on the
way:

- `failed_modules` lists the files that didn't parse or aren't valid modules. They are skipped,
  along with the modules that import them, and the rest is still checked.
- `graph_failed` means that an import wasn't found or that the imports form a cycle. Compilation stops
  there.

## Finding a module

`import A.B.C` is looked up as `A/B/C.flx` under each module root (`ModuleRoot`). A root is one of
these:

- **Unscoped:** it can satisfy any import. This is what `--root` adds.
- **Scoped to a package:** it only satisfies imports that start with the package's name. Two packages
  can therefore each have a module called `Json`.

Finding the same module under two roots is an error (`E027`), since either could be meant.

## Checking a file

- A file with a `module` declaration is a module. A file without one is a script, which can be run
  but not imported.
- A file holds at most one module.
- The module's name must match its path, or the error is `E024`.

A file's syntax errors are reported before these.

## Order and cycles

`topo_order` in `module_order.rs` does a depth-first search and gives each module a place after
everything it imports. If the search comes back to a module it hasn't finished, the imports form a
cycle. The error is `E021`, and it shows the whole cycle and points to an import in it.

`topo_levels` groups the modules into levels. A module only imports from earlier levels, so the
modules in one level don't depend on each other. Both backends compile them in parallel.
