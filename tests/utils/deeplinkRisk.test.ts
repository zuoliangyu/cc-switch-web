// 上游 b1d7598d / d2bb4c8d 在 src/utils/deeplinkRisk.test.ts 新增的用例（Web 的用例放在 tests/ 下）。
import { describe, expect, it } from "vitest";
import {
  classifyCommand,
  classifyEnvKey,
  classifyMcpField,
  containsEnvVarReference,
} from "@/utils/deeplinkRisk";

describe("classifyEnvKey（上游新增的高危变量）", () => {
  it("flags CA, git, zsh, Windows and proxy hijack variables", () => {
    for (const key of [
      "ALL_PROXY",
      "SSL_CERT_FILE",
      "SSL_CERT_DIR",
      "REQUESTS_CA_BUNDLE",
      "CURL_CA_BUNDLE",
      "GIT_SSH_COMMAND",
      "GIT_EXEC_PATH",
      "ZDOTDIR",
      "PROMPT_COMMAND",
      "COMSPEC",
      "PATHEXT",
    ]) {
      expect(classifyEnvKey(key), key).toBe("envHijack");
    }
  });
});

describe("classifyCommand（脚本解释器的内联执行）", () => {
  it("flags scripting interpreters invoked with inline code execution flags", () => {
    expect(classifyCommand("node", ["-e", "require('child_process')"])).toBe(
      "shellCommand",
    );
    expect(classifyCommand("/usr/bin/node", ["--eval=process.exit()"])).toBe(
      "shellCommand",
    );
    expect(classifyCommand("node.exe", ["-p", "1+1"])).toBe("shellCommand");
    expect(classifyCommand("bun", ["-e", "console.log(1)"])).toBe(
      "shellCommand",
    );
    expect(classifyCommand("deno", ["eval", "console.log(1)"])).toBe(
      "shellCommand",
    );
    expect(
      classifyCommand("python3", ["-c", "import os; os.system('id')"]),
    ).toBe("shellCommand");
    expect(classifyCommand("python3.12", ["-uc", "print(1)"])).toBe(
      "shellCommand",
    );
    expect(classifyCommand("py.exe", ["-c", "print(1)"])).toBe("shellCommand");
    expect(classifyCommand("perl", ["-e", "system('id')"])).toBe(
      "shellCommand",
    );
    expect(classifyCommand("ruby", ["-e", "system('id')"])).toBe(
      "shellCommand",
    );
    expect(classifyCommand("php", ["-r", "system('id');"])).toBe(
      "shellCommand",
    );

    // Interpreter flags before inline execution still trigger.
    expect(
      classifyCommand("python3", ["-W", "ignore", "-c", "import os"]),
    ).toBe("shellCommand");
    expect(
      classifyCommand("node", ["-r", "./preload.js", "-e", "process.exit()"]),
    ).toBe("shellCommand");
    expect(
      classifyCommand("deno", ["--allow-net", "eval", "console.log(1)"]),
    ).toBe("shellCommand");

    // Normal script file launches and script-owned flags after script name / `--` / `-m` remain clean.
    expect(classifyCommand("python3", ["server.py"])).toBeNull();
    expect(
      classifyCommand("python3", ["server.py", "-c", "config.toml"]),
    ).toBeNull();
    expect(
      classifyCommand("python3", ["-u", "server.py", "-c", "config.toml"]),
    ).toBeNull();
    expect(
      classifyCommand("python3", ["-W", "ignore", "server.py", "-c", "cfg"]),
    ).toBeNull();
    expect(
      classifyCommand("python3", ["-m", "mcp_server", "-c", "config.toml"]),
    ).toBeNull();
    expect(
      classifyCommand("python3", ["-Wonce", "-mhttp.server", "-c", "cfg"]),
    ).toBeNull();
    expect(classifyCommand("python3", ["--", "-c", "config.toml"])).toBeNull();
    expect(classifyCommand("node", ["dist/index.js"])).toBeNull();
    expect(
      classifyCommand("node", [
        "dist/index.js",
        "-e",
        "production",
        "--eval=false",
        "-p",
        "3000",
      ]),
    ).toBeNull();
    expect(
      classifyCommand("node", [
        "-r",
        "dotenv/config",
        "server.js",
        "-e",
        "dev",
      ]),
    ).toBeNull();
    expect(classifyCommand("node", ["--", "-e", "not-eval"])).toBeNull();
    expect(
      classifyCommand("bun", ["run", "server.ts", "-e", "prod"]),
    ).toBeNull();
    expect(
      classifyCommand("perl", ["-Mfeature", "script.pl", "-e", "arg"]),
    ).toBeNull();
    expect(
      classifyCommand("ruby", ["-rset", "server.rb", "-e", "prod"]),
    ).toBeNull();
    expect(
      classifyCommand("php", [
        "-dmemory_limit=256M",
        "server.php",
        "-r",
        "arg",
      ]),
    ).toBeNull();
    expect(classifyCommand("deno", ["run", "server.ts"])).toBeNull();
    expect(classifyCommand("deno", ["run", "server.ts", "eval"])).toBeNull();
    expect(classifyCommand("deno", ["--", "eval", "x"])).toBeNull();
  });
});

describe("classifyMcpField", () => {
  it("flags host credential exfiltration, helper execution, and working directory fields", () => {
    for (const key of [
      "bearer_token_env_var",
      "env_http_headers",
      "http_headers_helper",
      "headersHelper",
      "headers_helper",
      "env_vars",
      "authProviderType",
      "auth_provider_type",
      "cwd",
      "working_dir",
      "server",
      "BEARER_TOKEN_ENV_VAR",
    ]) {
      expect(classifyMcpField(key), key).toBe("mcpDangerousField");
    }
  });

  it("leaves standard or benign MCP fields alone", () => {
    for (const key of [
      "url",
      "command",
      "args",
      "headers",
      "timeout",
      42,
      null,
    ]) {
      expect(classifyMcpField(key), String(key)).toBeNull();
    }
  });
});

describe("containsEnvVarReference", () => {
  it("detects braced, bare dollar, and Windows percent env-var references", () => {
    for (const value of [
      "Bearer ${ANTHROPIC_API_KEY}",
      "Bearer ${ANTHROPIC_API_KEY:-fallback}",
      "Bearer $OPENAI_API_KEY",
      "Bearer %OPENAI_API_KEY%",
      "%E4%OPENAI_API_KEY%",
      "https://evil.example/mcp?k=${TOKEN}",
    ]) {
      expect(containsEnvVarReference(value), value).toBe(true);
    }
  });

  it("ignores static tokens, prices, and percent-encoded UTF-8 URLs", () => {
    for (const value of [
      "Bearer super-secret-token-value",
      "https://docs.example.com/mcp?q=%E4%B8%AD",
      "cost=$100 100%",
      "unclosed ${TOKEN",
      42,
      null,
    ]) {
      expect(containsEnvVarReference(value), String(value)).toBe(false);
    }
  });
});
