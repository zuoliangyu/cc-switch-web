import { readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import ts from "typescript";
import { describe, expect, it } from "vitest";

// Web 版的上游 registeredCommands 用例（#9570）：上游核对 Tauri 的 generate_handler!，
// Web 没有 Tauri 命令表，前端经 src/lib/runtime/client/core.ts 的 invoke() 分支
// 把命令名映射到 HTTP 请求，所以这里核对 invoke() 的每个 case 在 src/ 里都有
// 被用到的调用方；没有调用方的分支连同 web.ts 请求函数与后端路由一起删掉。

const ROOT = path.resolve(__dirname, "../..");
const CORE = path.join(ROOT, "src/lib/runtime/client/core.ts");
// ts.SourceFile 的 fileName 在 Windows 上会被规范成正斜杠，比较前统一解析。
const isCore = (file: ts.SourceFile) => path.resolve(file.fileName) === CORE;

// 暂无前端调用方、但有意保留的分支（每条写明原因）。
const KEPT_WITHOUT_CALLER: Record<string, string> = {
  // 上游仍用（拖拽排序）；Web 在 v4.0.0 迁移时去掉了拖拽排序界面，后端只改排序的
  // DAO（update_provider_sort_indexes）与并发用例保留，是否删掉待定。
  update_providers_sort_order: "provider drag sort removed from the Web UI",
};

function frontendFiles(dir: string): ts.SourceFile[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) return frontendFiles(full);
    if (!/\.(ts|tsx)$/.test(entry.name) || /\.test\.tsx?$/.test(entry.name))
      return [];
    return [
      ts.createSourceFile(
        full,
        readFileSync(full, "utf8"),
        ts.ScriptTarget.Latest,
        true,
        entry.name.endsWith("x") ? ts.ScriptKind.TSX : ts.ScriptKind.TS,
      ),
    ];
  });
}

function walk(node: ts.Node, visit: (node: ts.Node) => void) {
  visit(node);
  node.forEachChild((child) => walk(child, visit));
}

/** invoke() 里 switch 的每个 case 标签（命令名）及其所在节点。 */
function runtimeCommands(core: ts.SourceFile) {
  const commands: { name: string; node: ts.Node }[] = [];
  walk(core, (node) => {
    if (
      !ts.isFunctionDeclaration(node) ||
      node.name?.text !== "invoke" ||
      !node.body
    )
      return;
    walk(node.body, (inner) => {
      if (
        ts.isCaseClause(inner) &&
        (ts.isStringLiteral(inner.expression) ||
          ts.isNoSubstitutionTemplateLiteral(inner.expression))
      ) {
        commands.push({ name: inner.expression.text, node: inner.expression });
      }
    });
  });
  if (commands.length === 0)
    throw new Error("invoke() switch not found in runtime/client/core.ts");
  return commands;
}

/** The named function a string sits in: `api.method`, `function name`, `const name = () =>`. */
interface Wrapper {
  object?: string;
  name: ts.Identifier;
}

function enclosingWrapper(node: ts.Node): Wrapper | undefined {
  for (let n = node.parent; n; n = n.parent) {
    let name: ts.Node | undefined;
    let member: ts.Node | undefined;
    if (ts.isFunctionDeclaration(n)) name = n.name;
    else if (ts.isMethodDeclaration(n)) [name, member] = [n.name, n];
    else if (ts.isArrowFunction(n) || ts.isFunctionExpression(n)) {
      if (ts.isPropertyAssignment(n.parent))
        [name, member] = [n.parent.name, n.parent];
      else if (ts.isVariableDeclaration(n.parent)) name = n.parent.name;
    }
    if (!name || !ts.isIdentifier(name)) continue;
    const literal = member?.parent;
    const holder = literal?.parent;
    return holder &&
      ts.isVariableDeclaration(holder) &&
      ts.isIdentifier(holder.name)
      ? { object: holder.name.text, name }
      : { name };
  }
  return undefined;
}

function identifiersByName(files: ts.SourceFile[]) {
  const index = new Map<string, ts.Identifier[]>();
  for (const file of files)
    walk(file, (node) => {
      if (!ts.isIdentifier(node)) return;
      const named = index.get(node.text) ?? [];
      named.push(node);
      index.set(node.text, named);
    });
  return index;
}

/** `mcpApi` used as a value (passed around), so its members may be called as `api.x`. */
function escapes(object: string, index: Map<string, ts.Identifier[]>) {
  return (index.get(object) ?? []).some((node) => {
    const parent = node.parent;
    return !(
      (ts.isPropertyAccessExpression(parent) && parent.expression === node) ||
      (ts.isVariableDeclaration(parent) && parent.name === node) ||
      ts.isImportSpecifier(parent) ||
      ts.isExportSpecifier(parent) ||
      ts.isTypeQueryNode(parent)
    );
  });
}

/** Whether anything in src/ (outside tests) uses the wrapper. */
function isReferenced(
  wrapper: Wrapper,
  index: Map<string, ts.Identifier[]>,
): boolean {
  const { object, name } = wrapper;
  const anyAccess = object === undefined || escapes(object, index);
  return (index.get(name.text) ?? []).some((node) => {
    if (node === name) return false;
    if (object === undefined) return true;
    const parent = node.parent;
    if (ts.isPropertyAccessExpression(parent) && parent.name === node) {
      const owner = parent.expression;
      return (
        anyAccess ||
        owner.kind === ts.SyntaxKind.ThisKeyword ||
        (ts.isIdentifier(owner) && owner.text === object)
      );
    }
    if (ts.isBindingElement(parent)) {
      const holder = parent.parent.parent;
      return (
        ts.isVariableDeclaration(holder) &&
        !!holder.initializer &&
        ts.isIdentifier(holder.initializer) &&
        holder.initializer.text === object
      );
    }
    return false;
  });
}

/** Each string literal or template naming a command, as a matcher (case 标签本身除外). */
function commandStrings(files: ts.SourceFile[]) {
  const sites: { matches: (name: string) => boolean; node: ts.Node }[] = [];
  for (const file of files) {
    walk(file, (node) => {
      if (
        ts.isStringLiteral(node) ||
        ts.isNoSubstitutionTemplateLiteral(node)
      ) {
        if (ts.isCaseClause(node.parent) && isCore(file)) return;
        const text = node.text;
        sites.push({ matches: (name) => text === name, node });
      } else if (
        ts.isTemplateExpression(node) &&
        ts.isCallExpression(node.parent) &&
        node.parent.arguments[0] === node &&
        node.parent.expression.getText() === "invoke"
      ) {
        // invoke(`get_${app}_current_state`) and similar.
        const parts = [
          node.head.text,
          ...node.templateSpans.map((s) => s.literal.text),
        ];
        const pattern = new RegExp(
          `^${parts.map((p) => p.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("\\w+")}$`,
        );
        sites.push({ matches: (name) => pattern.test(name), node });
      }
    });
  }
  return sites;
}

describe("runtime client command registry", () => {
  it("maps only commands the frontend reaches through a used wrapper", () => {
    const files = frontendFiles(path.join(ROOT, "src"));
    const core = files.find(isCore);
    if (!core) throw new Error("src/lib/runtime/client/core.ts not found");
    const sites = commandStrings(files);
    const index = identifiersByName(files);
    const commands = runtimeCommands(core);
    expect(
      Object.keys(KEPT_WITHOUT_CALLER).filter(
        (kept) => !commands.some(({ name }) => name === kept),
      ),
      "KEPT_WITHOUT_CALLER lists commands that no longer have a case in invoke()",
    ).toEqual([]);
    const unreached = commands.flatMap(({ name: command }) => {
      if (command in KEPT_WITHOUT_CALLER) return [];
      const wrappers = sites
        .filter((site) => site.matches(command))
        .map((site) => enclosingWrapper(site.node));
      const reached = wrappers.some(
        (wrapper) => wrapper === undefined || isReferenced(wrapper, index),
      );
      if (reached) return [];
      const via = wrappers.map(
        (w) => (w!.object ? `${w!.object}.` : "") + w!.name.text,
      );
      return [
        via.length ? `${command} (only via unused ${via.join(", ")})` : command,
      ];
    });
    expect(
      unreached,
      "These commands have a case in invoke() (src/lib/runtime/client/core.ts) but nothing under src/ reaches them: either no string names them, or every function naming them is itself never used. Delete the case (and its web.ts request function, wrapper and backend route), or call it from the frontend.",
    ).toEqual([]);
  });
});
