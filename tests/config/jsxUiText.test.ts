import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import ts from "typescript";
import { describe, expect, it } from "vitest";

// Chinese (or any CJK) text written straight into JSX shows untranslated in
// every other language. UI text goes through t() and the locale files.
describe("UI text in JSX", () => {
  const src = path.resolve(__dirname, "../../src");
  const cjk = /[぀-ヿ㐀-鿿가-힯]/;

  // <p>文本</p>, title="文本", {"文本"}
  const jsxString = (node: ts.Node): string | undefined => {
    if (ts.isJsxText(node)) return node.text;
    if (ts.isJsxAttribute(node) && node.initializer) {
      if (ts.isStringLiteral(node.initializer)) return node.initializer.text;
    }
    if (ts.isJsxExpression(node) && node.expression) {
      if (ts.isStringLiteralLike(node.expression)) return node.expression.text;
    }
    return undefined;
  };

  it("has no CJK text in JSX", () => {
    const found: string[] = [];
    const files = readdirSync(src, { recursive: true, encoding: "utf8" });
    for (const file of files.filter((f) => f.endsWith(".tsx"))) {
      const source = ts.createSourceFile(
        file,
        readFileSync(path.join(src, file), "utf8"),
        ts.ScriptTarget.Latest,
        true,
        ts.ScriptKind.TSX,
      );
      const visit = (node: ts.Node) => {
        const text = jsxString(node);
        if (text !== undefined && cjk.test(text)) {
          const { line } = source.getLineAndCharacterOfPosition(
            node.getStart(source),
          );
          found.push(`${file}:${line + 1}: ${text.trim()}`);
        }
        node.forEachChild(visit);
      };
      visit(source);
    }
    expect(found).toEqual([]);
  });
});
