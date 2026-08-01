# TypeScript Finalization v4

The previous configuration placed application compiler options and a project
reference in the same `tsconfig.json`. Adding `noEmit` to the referenced Node
configuration then triggered TS6310 during `tsc -b`.

The corrected structure is solution-style:

- `tsconfig.json`: references only;
- `tsconfig.app.json`: React application type-checking with `noEmit`;
- `tsconfig.node.json`: Vite configuration type-checking with `noEmit`.

Vite remains responsible for JavaScript emission and bundling.
