/**
 * TypeScript compiler API walker — two-pass LSIF emitter.
 *
 * Pass 1  (definitions): walks every project source file and emits a
 *   resultSet + definitionResult + referenceResult for each named declaration
 *   (class, interface, function, method, variable). Ranges at definition sites
 *   are linked via `next` and `item/definitions`.
 *
 * Pass 2  (references): re-walks every file and emits:
 *   - RefCall          — call expressions resolved to a project declaration
 *   - RefImports       — named import specifiers resolved to a project declaration
 *   - RefJsx           — JSX element usages (<Foo/>) resolved to the component
 *   - IsImplementation — `implements` clauses resolved to a project interface
 *   - Overrides        — method declarations that shadow a base-class method
 *
 * The two-pass design is necessary because a reference in file A can point to
 * a declaration in file B that hasn't been visited yet in a single pass.
 *
 * Visitor functions (`visitDef`, `visitRef`) are defined at module level and
 * receive all mutable state through a context object so no new closure is
 * allocated per source file iteration.
 */

import * as ts from 'typescript/ast';
import { API, SymbolFlags, type Checker, type Symbol as TsSymbol } from 'typescript/sync';
import * as fs from 'fs';
import * as path from 'path';
import { Emitter } from './emitter';
import { assertFilesContained, isUnderRoot, resolveRoot, sanitizeTsconfig } from './security';

interface SymbolInfo {
  resultSetId: number;
  definitionResultId: number;
  referenceResultId: number;
  /** Set lazily when the first `implements` clause targets this symbol. */
  implementationResultId?: number;
  /** Document vertex ID of the file that contains the primary declaration. */
  documentId: number;
}

interface DefCtx {
  sf: ts.SourceFile;
  docId: number;
  defRangeIds: number[];
  symbolInfos: Map<number, SymbolInfo>;
  checker: Checker;
  emitter: Emitter;
  /** Absolute path to the tsconfig directory — used to compute repo-relative VName paths. */
  basePath: string;
}

interface RefCtx {
  sf: ts.SourceFile;
  docId: number;
  refRangeIds: number[];
  symbolInfos: Map<number, SymbolInfo>;
  checker: Checker;
  emitter: Emitter;
}

export function walk(tsconfigPath: string, emitter: Emitter, rootDir?: string): void {
  // TypeScript 7 runs the compiler as a native process behind this API. The
  // emitter bundle ships that binary beside itself (scripts/bundle-emitters.sh);
  // run from a checkout, the typescript package finds its own.
  const bundledTsc = path.join(
    __dirname,
    'travsr-lsif-ts-native',
    process.platform === 'win32' ? 'tsc.exe' : 'tsc'
  );
  const api = new API({
    cwd: path.dirname(tsconfigPath),
    ...(fs.existsSync(bundledTsc) ? { tsserverPath: bundledTsc } : {}),
    // The API infers this by probing its own import.meta.url, which the
    // CommonJS bundle does not have. The same probe, on this file.
    useCaseSensitiveFileNames:
      process.platform !== 'win32' &&
      !fs.existsSync(__filename.replace(/\w/g, (c) => (c === c.toUpperCase() ? c.toLowerCase() : c.toUpperCase()))),
  });
  try {
    walkWith(api, tsconfigPath, emitter, rootDir);
  } finally {
    api.close();
  }
}

function walkWith(api: API, tsconfigPath: string, emitter: Emitter, rootDir?: string): void {
  const configFile = api.readConfigFile(tsconfigPath);
  if (configFile.error) {
    throw new Error(`tsconfig parse error: ${configFile.error.text}`);
  }

  // basePath drives three things: how relative config paths resolve, how VName
  // paths are computed (path.relative(basePath, file)), and the SEC-003
  // containment root. Normally that is the tsconfig's own directory. When
  // `rootDir` is supplied the tsconfig is a synthesized ephemeral file living
  // outside the repo (#833) whose `files[]` are absolute paths into the repo;
  // basePath must then be the real repo root so emitted paths stay
  // repo-relative and match the tree-sitter node ids the Rust side computes.
  const basePath = rootDir ? path.resolve(rootDir) : path.dirname(tsconfigPath);

  // SEC-003 — Check 1: reject plugins / escaping extends / escaping references
  // before handing the config to the TS compiler. Hard error, no fallback.
  sanitizeTsconfig(configFile.config, basePath);

  // The config's own relative paths (`include`, `rootDir`) resolve against
  // its own directory. `--root` only moves emitted paths and the containment
  // root: read against the repo root, a project tsconfig one level down
  // matched nothing and emitted no documents.
  const parsed = api.parseJsonConfigFileContent(configFile.config, {
    configDirectory: path.dirname(tsconfigPath),
  });

  // A plugin inherited through `extends` lands in parsed.options here even
  // though sanitizeTsconfig only saw this file's own keys. createProgram
  // ignores plugins, but drop them so the compiler input carries none.
  parsed.options.plugins = undefined;

  // SEC-003 — Check 2: every resolved file must be inside the project root.
  // Uses realpathSync to follow symlinks. Catches malicious globs and files[].
  const repoRoot = resolveRoot(basePath);
  assertFilesContained(parsed.fileNames, repoRoot);

  const fileSet = new Set(parsed.fileNames.map((f) => path.normalize(f)));

  const program = api.createProgram(parsed.fileNames, parsed.options);
  const checker = program.getProject().checker;

  // SEC-003 — Check 3: belt-and-suspenders filter so a future refactor cannot
  // bypass checks 1 & 2 and accidentally emit ranges for out-of-root files.
  const projectFiles = parsed.fileNames
    .map((f) => program.getSourceFile(f))
    .filter(
      (sf): sf is ts.SourceFile =>
        sf !== undefined &&
        !sf.isDeclarationFile &&
        fileSet.has(path.normalize(sf.fileName)) &&
        isUnderRoot(sf.fileName, repoRoot)
    );

  emitter.emitMetaData(basePath);
  const projectId = emitter.emitProject();

  // document vertex ID keyed by normalized file name
  const documentIds = new Map<string, number>();
  for (const sf of projectFiles) {
    const docId = emitter.emitDocument(sf.fileName);
    documentIds.set(path.normalize(sf.fileName), docId);
  }

  emitter.emitContains(projectId, Array.from(documentIds.values()));

  // symbol → LSIF result-set data (populated in pass 1)
  const symbolInfos = new Map<number, SymbolInfo>();

  // ── Pass 1: definitions ────────────────────────────────────────────────────
  for (const sf of projectFiles) {
    const defRangeIds: number[] = [];
    const ctx: DefCtx = {
      sf,
      docId: documentIds.get(path.normalize(sf.fileName))!,
      defRangeIds,
      symbolInfos,
      checker,
      emitter,
      basePath,
    };
    visitDef(sf, ctx);
    emitter.emitContains(ctx.docId, defRangeIds);
  }

  // ── Pass 2: references ────────────────────────────────────────────────────
  for (const sf of projectFiles) {
    const refRangeIds: number[] = [];
    const ctx: RefCtx = {
      sf,
      docId: documentIds.get(path.normalize(sf.fileName))!,
      refRangeIds,
      symbolInfos,
      checker,
      emitter,
    };
    visitRef(sf, ctx);
    emitter.emitContains(ctx.docId, refRangeIds);
  }
}

// ── Pass-1 visitor (module-level — one function object, no per-file allocation) ──

function visitDef(node: ts.Node, ctx: DefCtx): void {
  const [symbol, nameNode, owner] = resolveDeclarationSymbol(node, ctx.checker);

  if (symbol && nameNode) {
    if (!ctx.symbolInfos.has(symbol.id)) {
      const vname = computeTravsrVName(node, ctx.sf, ctx.basePath, owner);
      const resultSetId = ctx.emitter.emitResultSet(vname);
      const defResultId = ctx.emitter.emitDefinitionResult();
      const refResultId = ctx.emitter.emitReferenceResult();
      ctx.emitter.emitEdge('textDocument/definition', resultSetId, defResultId);
      ctx.emitter.emitEdge('textDocument/references', resultSetId, refResultId);
      ctx.symbolInfos.set(symbol.id, {
        resultSetId,
        definitionResultId: defResultId,
        referenceResultId: refResultId,
        documentId: ctx.docId,
      });
    }

    const info = ctx.symbolInfos.get(symbol.id)!;
    const rangeId = ctx.emitter.emitRange(ctx.sf, nameNode);
    ctx.emitter.emitEdge('next', rangeId, info.resultSetId);
    ctx.emitter.emitItem(info.definitionResultId, [rangeId], ctx.docId, 'definitions');
    ctx.defRangeIds.push(rangeId);
  }

  node.forEachChild((child) => visitDef(child, ctx));
}

// ── Pass-2 visitor (module-level — one function object, no per-file allocation) ──

function visitRef(node: ts.Node, ctx: RefCtx): void {
  // ── RefCall: call expressions, and `new` as a call to the class ──────────
  if (ts.isCallExpression(node) || ts.isNewExpression(node)) {
    const info = resolveRefTarget(node.expression, ctx.checker, ctx.symbolInfos);
    if (info) {
      const rangeId = ctx.emitter.emitRange(ctx.sf, node.expression);
      ctx.emitter.emitEdge('next', rangeId, info.resultSetId);
      ctx.emitter.emitItem(info.referenceResultId, [rangeId], ctx.docId, 'references');
      ctx.refRangeIds.push(rangeId);
    }
  }

  // ── RefImports: named import specifiers ──────────────────────────────────
  if (ts.isImportSpecifier(node)) {
    // Symbol resolution uses `node.propertyName ?? node.name` (the *imported*
    // name) to follow aliases: for `import { Foo as Bar }`, propertyName is
    // `Foo` and name is `Bar`. We resolve to Foo's resultSet so that every
    // usage of the alias appears as a reference to the original declaration.
    // The range is emitted on `node.name` (the local alias) — intentional:
    // the alias token is what the editor highlights on hover/go-to-refs.
    const importedName = node.propertyName ?? node.name;
    const info = resolveRefTarget(importedName, ctx.checker, ctx.symbolInfos);
    if (info) {
      const rangeId = ctx.emitter.emitRange(ctx.sf, node.name);
      ctx.emitter.emitEdge('next', rangeId, info.resultSetId);
      ctx.emitter.emitItem(info.referenceResultId, [rangeId], ctx.docId, 'references', false);
      ctx.refRangeIds.push(rangeId);
    }
  }

  // ── RefMember: `Tone.Warm` reads an enum member, `this.itemsByFile` reads a
  // class field or interface member ──────────────────────────────────────
  // Not a call, so recorded as a use site only. A property access that is the
  // callee of a call/new (`this.cb()` on a callable field) is already recorded
  // with travsr_call=true by the RefCall arm above; a property access that is
  // the tag of a JSX element (`<this.Comp/>`, `<Menu.Item/>`) is likewise
  // already recorded by the RefJsx arm below. Recording either again here would
  // double-count the field and emit a nested, overlapping range, so skip both.
  // The `(EnumMember | Property)` flag gate below is what excludes a method used
  // as a value (SymbolFlags.Method, not Property): methods are pass-1 symbols
  // too, so resolveRefTargetFromSymbol would resolve one; only the flag gate
  // keeps `const f = obj.method` from recording a spurious non-call reference.
  if (
    ts.isPropertyAccessExpression(node) &&
    !(
      (ts.isCallExpression(node.parent) || ts.isNewExpression(node.parent)) &&
      node.parent.expression === node
    ) &&
    !(
      (ts.isJsxOpeningElement(node.parent) || ts.isJsxSelfClosingElement(node.parent)) &&
      node.parent.tagName === node
    )
  ) {
    // Resolve the accessed symbol once: both the flag gate and the resultSet
    // lookup need it, and this arm now runs for every property access.
    const sym = ctx.checker.getSymbolAtLocation(node.name);
    if (((sym?.flags ?? 0) & (SymbolFlags.EnumMember | SymbolFlags.Property)) !== 0) {
      const info = resolveRefTargetFromSymbol(sym, ctx.checker, ctx.symbolInfos);
      if (info) {
        const rangeId = ctx.emitter.emitRange(ctx.sf, node.name);
        ctx.emitter.emitEdge('next', rangeId, info.resultSetId);
        ctx.emitter.emitItem(info.referenceResultId, [rangeId], ctx.docId, 'references', false);
        ctx.refRangeIds.push(rangeId);
      }
    }
  }

  // ── RefJsx: <Foo/> and <Foo> usage resolves to the component declaration ──
  // A JSX element is a usage of its tag. The TS AST models it as a
  // JsxOpeningElement / JsxSelfClosingElement, not a CallExpression, so the
  // RefCall arm above never sees it. Resolve the tag name the same way a callee
  // is resolved; intrinsic lowercase tags (<div>) have no project symbol and
  // fall out. isCall defaults to true so the rendering component is recorded as
  // a caller, which is what get_callers and blast radius need.
  if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
    const info = resolveRefTarget(node.tagName, ctx.checker, ctx.symbolInfos);
    if (info) {
      const rangeId = ctx.emitter.emitRange(ctx.sf, node.tagName);
      ctx.emitter.emitEdge('next', rangeId, info.resultSetId);
      ctx.emitter.emitItem(info.referenceResultId, [rangeId], ctx.docId, 'references');
      ctx.refRangeIds.push(rangeId);
    }
  }

  // ── IsImplementation + Overrides ─────────────────────────────────────────
  if (ts.isClassDeclaration(node) && node.heritageClauses) {
    const classSymbol = node.name ? ctx.checker.getSymbolAtLocation(node.name) : undefined;

    for (const clause of node.heritageClauses) {
      // IsImplementation
      if (clause.token === ts.SyntaxKind.ImplementsKeyword) {
        for (const typeExpr of clause.types) {
          const ifaceType = ctx.checker.getTypeAtLocation(typeExpr);
          const ifaceSymbol = resolveAlias(ifaceType.getSymbol(), ctx.checker);
          if (!ifaceSymbol || !ctx.symbolInfos.has(ifaceSymbol.id)) continue;

          const ifaceInfo = ctx.symbolInfos.get(ifaceSymbol.id)!;

          // Lazily create implementationResult for this interface
          if (ifaceInfo.implementationResultId === undefined) {
            const implId = ctx.emitter.emitImplementationResult();
            ctx.emitter.emitEdge('textDocument/implementation', ifaceInfo.resultSetId, implId);
            ifaceInfo.implementationResultId = implId;
          }

          if (classSymbol && ctx.symbolInfos.has(classSymbol.id)) {
            // TS 7 also types a JSDoc `@implements` as a TypeReferenceNode.
            const target = ts.isExpressionWithTypeArguments(typeExpr)
              ? typeExpr.expression
              : typeExpr.typeName;
            const rangeId = ctx.emitter.emitRange(ctx.sf, target);
            ctx.emitter.emitEdge('next', rangeId, ifaceInfo.resultSetId);
            ctx.emitter.emitItem(
              ifaceInfo.implementationResultId,
              [rangeId],
              ctx.docId,
              'implementationResults'
            );
            ctx.refRangeIds.push(rangeId);
          }
        }
      }

      // Overrides
      if (clause.token === ts.SyntaxKind.ExtendsKeyword) {
        for (const typeExpr of clause.types) {
          const baseType = ctx.checker.getTypeAtLocation(typeExpr);

          for (const member of node.members) {
            if (!ts.isMethodDeclaration(member) || !ts.isIdentifier(member.name)) continue;

            const baseMemberSymbol = ctx.checker.getPropertyOfType(baseType, member.name.text);
            const resolved = resolveAlias(baseMemberSymbol, ctx.checker);
            if (!resolved || !ctx.symbolInfos.has(resolved.id)) continue;

            const baseInfo = ctx.symbolInfos.get(resolved.id)!;
            const rangeId = ctx.emitter.emitRange(ctx.sf, member.name);
            ctx.emitter.emitEdge('next', rangeId, baseInfo.resultSetId);
            ctx.emitter.emitItem(
              baseInfo.referenceResultId,
              [rangeId],
              ctx.docId,
              'references',
              false
            );
            ctx.refRangeIds.push(rangeId);
          }
        }
      }
    }
  }

  node.forEachChild((child) => visitRef(child, ctx));
}

// ── Helpers ───────────────────────────────────────────────────────────────────

/**
 * Compute the Travsr VName for a declaration node.
 *
 * Signature format is identical to travsr-analysis/src/typescript.rs (the
 * tree-sitter parser) so that the Rust LSIF ingester can deterministically
 * compute the same BLAKE3 NodeId and match LSIF resultSets to
 * Tree-sitter-indexed nodes without a store lookup.
 *
 *   class:ClassName          → ClassDeclaration
 *   fn:funcName              → FunctionDeclaration, or a TOP-LEVEL variable
 *                              whose initializer is an arrow function or
 *                              function expression (tree-sitter classifies
 *                              those as functions, not variables — N4a)
 *   method:ClassName.name    → MethodDeclaration (requires parent class walk)
 *   var:varName              → TOP-LEVEL VariableDeclaration
 *   interface:InterfaceName  → InterfaceDeclaration
 *   variant:Enum.Member      → EnumMember with an identifier name
 *   field:Owner.name         → PropertyDeclaration / PropertySignature, owner
 *                              being the nearest named class or interface
 *                              (#757; mirrors typescript.rs find_parent_type)
 *
 * Returns undefined for unrecognised node kinds AND for non-top-level variable
 * declarations — the caller omits travsr_vname in that case, so the resultSet
 * is still valid LSIF, just opaque to the Rust side.
 *
 * The variable rules exist because the ingester builds edges to these ids and
 * tree-sitter owns the nodes (issue #755 item 1): any signature this function
 * computes differently from tree-sitter is an edge to a node that does not
 * exist — an orphan `fsck` flags on a fresh index. Tree-sitter's variable rules
 * are exactly two (typescript.rs, the `topvar` arm): only program-child
 * declarators become nodes at all (locals are dropped), and a declarator whose
 * value is an arrow function or function expression is a `fn:`, not a `var:`.
 * `const shout = (s) => …` referenced from two files used to produce two
 * orphan edges to a `var:shout` node that was never written.
 */
function computeTravsrVName(
  node: ts.Node,
  sf: ts.SourceFile,
  basePath: string,
  owner?: string
): { path: string; signature: string } | undefined {
  const relPath = path.relative(basePath, sf.fileName).replace(/\\/g, '/');
  let signature: string;

  if (ts.isClassDeclaration(node) && node.name) {
    signature = `class:${node.name.text}`;
  } else if (ts.isInterfaceDeclaration(node) && node.name) {
    signature = `interface:${node.name.text}`;
  } else if (ts.isFunctionDeclaration(node) && node.name) {
    signature = `fn:${node.name.text}`;
  } else if (ts.isMethodDeclaration(node) && ts.isIdentifier(node.name)) {
    const className = findParentClassName(node) ?? '<anonymous>';
    signature = `method:${className}.${node.name.text}`;
  } else if (
    ts.isMethodSignatureDeclaration(node) &&
    ts.isIdentifier(node.name) &&
    ts.isInterfaceDeclaration(node.parent)
  ) {
    // An interface method: tree-sitter names it `method:Iface.name` too.
    signature = `method:${node.parent.name.text}.${node.name.text}`;
  } else if (ts.isEnumMember(node) && ts.isIdentifier(node.name)) {
    signature = `variant:${(node.parent as ts.EnumDeclaration).name.text}.${node.name.text}`;
  } else if (
    (ts.isPropertyDeclaration(node) || ts.isPropertySignatureDeclaration(node)) &&
    ts.isIdentifier(node.name)
  ) {
    // #757: a class field / interface member is `field:Owner.name`. The owner
    // is the nearest named class or interface, resolved once by the caller
    // (resolveDeclarationSymbol) and passed in. A member of an anonymous class
    // expression or a bare object type (`type T = { x }`) has no named owner;
    // resolveDeclarationSymbol drops it in pass 1 (returns [undefined, undefined])
    // and tree-sitter writes no node for it either, so this branch is only
    // reached with an owner defined.
    signature = `field:${owner}.${node.name.text}`;
  } else if (ts.isVariableDeclaration(node) && ts.isIdentifier(node.name)) {
    // Tree-sitter only indexes program-child declarators (`(program
    // (lexical_declaration (variable_declarator)))`). A local has no node, so
    // a vname here would guarantee an orphan edge for every reference to it.
    // In the TS AST a top-level declarator is VariableDeclaration →
    // VariableDeclarationList → VariableStatement whose parent is the
    // SourceFile; `for (const x of …)` heads and catch bindings have other
    // parents and correctly fall out here too.
    const stmt = node.parent !== undefined ? node.parent.parent : undefined;
    if (stmt === undefined || !ts.isVariableStatement(stmt) || !ts.isSourceFile(stmt.parent)) {
      return undefined;
    }
    // `declare const x` parses as `(program (ambient_declaration
    // (lexical_declaration (variable_declarator))))` in the tree-sitter
    // grammar, so the declarator is a grandchild of `ambient_declaration` and
    // none of the four `@topvar` patterns match: no node is written. A
    // `declare` modifier does not change the TS parent chain, so the test above
    // passes and this one is what keeps the emitter from naming a node that
    // does not exist. `declare module` / `namespace` bodies are already out,
    // since their statements' parent is a block rather than the SourceFile.
    if (stmt.modifiers?.some((m) => m.kind === ts.SyntaxKind.DeclareKeyword)) {
      return undefined;
    }
    const init = node.initializer;
    // Generators are excluded deliberately. `typescript.rs` classifies on the
    // tree-sitter node kind, `matches!(v.kind(), "arrow_function" |
    // "function_expression")`, and `function*` parses as a distinct
    // `generator_function` kind, so tree-sitter writes `var:`. In the TS AST a
    // generator IS a FunctionExpression (with an `asteriskToken`), so treating
    // every function expression as `fn:` would name `fn:` for a node written as
    // `var:` and orphan every reference to it. Arrow functions cannot be
    // generators, so only the function-expression arm needs the guard.
    const isFn =
      init !== undefined &&
      (ts.isArrowFunction(init) ||
        (ts.isFunctionExpression(init) && init.asteriskToken === undefined));
    signature = `${isFn ? 'fn' : 'var'}:${node.name.getText(sf)}`;
  } else {
    return undefined;
  }

  return { path: relPath, signature };
}

/** Walk up the AST from a method node to find the enclosing class name. */
function findParentClassName(node: ts.Node): string | undefined {
  let current: ts.Node | undefined = node.parent;
  while (current) {
    if (ts.isClassDeclaration(current) && current.name) {
      return current.name.text;
    }
    current = current.parent;
  }
  return undefined;
}

/**
 * Owner name for a class field or interface member, mirroring
 * `find_parent_type` in travsr-analysis/src/typescript.rs so the emitter and
 * tree-sitter compute the same `field:Owner.name`. Walks up (through object
 * types, exactly as the Rust walk does) to the nearest class or interface and
 * returns its name. An anonymous class expression stops the walk and yields
 * undefined — matching the Rust `?` that returns None when the class node has
 * no name rather than climbing to an outer owner.
 */
function findParentType(node: ts.Node): string | undefined {
  let current: ts.Node | undefined = node.parent;
  while (current) {
    if (ts.isClassDeclaration(current) || ts.isClassExpression(current)) {
      return current.name?.text;
    }
    if (ts.isInterfaceDeclaration(current)) {
      return current.name.text;
    }
    current = current.parent;
  }
  return undefined;
}

/**
 * Given a declaration node, return [symbol, nameNode] if it is a named
 * declaration kind we want to index, otherwise [undefined, undefined].
 */
function resolveDeclarationSymbol(
  node: ts.Node,
  checker: Checker
): [TsSymbol | undefined, ts.Node | undefined, string?] {
  if (ts.isClassDeclaration(node) && node.name) {
    return [checker.getSymbolAtLocation(node.name), node.name];
  }
  if (ts.isInterfaceDeclaration(node) && node.name) {
    return [checker.getSymbolAtLocation(node.name), node.name];
  }
  if (ts.isFunctionDeclaration(node) && node.name) {
    return [checker.getSymbolAtLocation(node.name), node.name];
  }
  if (
    (ts.isMethodDeclaration(node) || ts.isMethodSignatureDeclaration(node)) &&
    ts.isIdentifier(node.name)
  ) {
    return [checker.getSymbolAtLocation(node.name), node.name];
  }
  if (ts.isVariableDeclaration(node) && ts.isIdentifier(node.name)) {
    return [checker.getSymbolAtLocation(node.name), node.name];
  }
  if (ts.isEnumMember(node) && ts.isIdentifier(node.name)) {
    return [checker.getSymbolAtLocation(node.name), node.name];
  }
  if (
    (ts.isPropertyDeclaration(node) || ts.isPropertySignatureDeclaration(node)) &&
    ts.isIdentifier(node.name)
  ) {
    // Only a class field or interface member (a named owner) becomes a
    // `field:Owner.name` node. An inline object-type member (`type T = { x }`)
    // has no owner, so computeTravsrVName drops it; registering it here anyway
    // would emit an opaque, signature-less resultSet that maps to no graph node
    // (tree-sitter drops it too). Gate on the owner so pass 1 matches the drop,
    // and hand the resolved owner back so computeTravsrVName does not walk the
    // parent chain a second time.
    const owner = findParentType(node);
    if (owner === undefined) {
      return [undefined, undefined];
    }
    return [checker.getSymbolAtLocation(node.name), node.name, owner];
  }
  return [undefined, undefined];
}

/**
 * Resolve a reference node to a SymbolInfo entry from pass 1.
 * Follows alias chains so `import { Foo }` resolves to Foo's declaration.
 */
function resolveRefTarget(
  node: ts.Node,
  checker: Checker,
  symbolInfos: Map<number, SymbolInfo>
): SymbolInfo | undefined {
  return resolveRefTargetFromSymbol(checker.getSymbolAtLocation(node), checker, symbolInfos);
}

/**
 * Resolve an already-looked-up symbol to its pass-1 SymbolInfo. Split out of
 * resolveRefTarget so a caller that has already called getSymbolAtLocation (the
 * RefMember flag gate, which now runs for every property access) does not pay
 * for a second identical lookup.
 */
function resolveRefTargetFromSymbol(
  raw: TsSymbol | undefined,
  checker: Checker,
  symbolInfos: Map<number, SymbolInfo>
): SymbolInfo | undefined {
  const resolved = resolveAlias(raw, checker);
  if (!resolved) return undefined;
  const info = symbolInfos.get(resolved.id);
  if (info) return info;
  // A CommonJS export reaches its members through a transient copy of the
  // symbol; the declaration's own name still holds the pass-1 symbol.
  const decl = resolved.valueDeclaration?.resolve();
  const name = decl && ts.getNameOfDeclaration(decl);
  const declared = name && checker.getSymbolAtLocation(name);
  return declared ? symbolInfos.get(declared.id) : undefined;
}

/** Follow alias chain; returns undefined if input is undefined. */
function resolveAlias(
  sym: TsSymbol | undefined,
  checker: Checker
): TsSymbol | undefined {
  if (!sym) return undefined;
  if ((sym.flags & SymbolFlags.Alias) !== 0) {
    return checker.getAliasedSymbol(sym);
  }
  return sym;
}
