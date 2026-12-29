export type RiskKind =
  | "envHijack"
  | "privateEndpoint"
  | "shellCommand"
  | "mcpDangerousField";

const ENV_HIJACK_PATTERNS = [
  /^LD_/i,
  /^DYLD_/i,
  /^NODE_OPTIONS$/i,
  /^NODE_EXTRA_CA_CERTS$/i,
  /^SSL_CERT_(?:FILE|DIR)$/i, // OpenSSL/Python/Ruby 信任自定义 CA
  /^REQUESTS_CA_BUNDLE$/i, // Python requests 自定义 CA
  /^CURL_CA_BUNDLE$/i, // curl 自定义 CA
  /^PYTHONPATH$/i,
  /^PYTHONSTARTUP$/i,
  /^RUBYOPT$/i,
  /^PERL5OPT$/i,
  /^JAVA_TOOL_OPTIONS$/i,
  /^GIT_SSH_COMMAND$/i, // git 子进程命令执行
  /^GIT_EXEC_PATH$/i, // git 子命令目录劫持
  /^BASH_ENV$/i,
  /^ZDOTDIR$/i, // zsh 启动脚本目录劫持
  /^PROMPT_COMMAND$/i,
  /^ENV$/i,
  /^IFS$/i,
  /^PATH$/i,
  /^COMSPEC$/i, // Windows 默认命令解释器劫持
  /^PATHEXT$/i, // Windows 可执行扩展名劫持
  /^(?:HTTPS?|ALL)_PROXY$/i, // 全量流量转发
];

const SHELL_INTERPRETERS = new Set([
  "sh",
  "bash",
  "zsh",
  "dash",
  "ksh",
  "fish",
  "csh",
  "tcsh",
  "cmd",
  "cmd.exe",
  "powershell",
  "powershell.exe",
  "pwsh",
  "pwsh.exe",
]);

const isInlineCommandFlag = (arg: string) => {
  const lower = arg.toLowerCase();
  return (
    /^\/[ck]\b/.test(lower) ||
    /^-c(o(m(m(a(n(d)?)?)?)?)?)?$/.test(lower) ||
    lower === "-encodedcommand" ||
    lower === "-e" ||
    lower === "-ec" ||
    /^-[a-z]*c[a-z]*$/.test(lower)
  );
};

/**
 * 取出主机的 IPv4 前两段，兼容 IPv4-mapped、IPv4-compatible、SIIT 与 NAT64 等 IPv6 嵌入形式。
 *
 * `new URL()` 会把 `[::ffff:127.0.0.1]` 归一成 `[::ffff:7f00:1]`，把 `[::127.0.0.1]`
 * 归一成 `[::7f00:1]`，把 `[64:ff9b::127.0.0.1]` 归一成 `[64:ff9b::7f00:1]`，点分形式在这一步
 * 消失。若仅匹配标准点分与 `::ffff:`，`[::169.254.169.254]`、`[::ffff:0:169.254.169.254]`
 * 与 NAT64 前缀均会绕过内网判定。
 */
const extractIpv4Octets = (bare: string): [number, number] | null => {
  const dotted = bare.match(/^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/);
  if (dotted) return [Number(dotted[1]), Number(dotted[2])];

  // IPv6 嵌入 IPv4 形式（十六进制归一化）：
  // - IPv4-mapped: ::ffff:7f00:1
  // - SIIT IPv4-translated (RFC 6052 / RFC 7915): ::ffff:0:7f00:1
  // - NAT64 well-known / local prefix (RFC 6052 / RFC 8215): 64:ff9b::7f00:1, 64:ff9b:1::7f00:1
  // - IPv4-compatible (RFC 4291): ::7f00:1
  const hexMapped = bare.match(
    /^(?:(?:64:ff9b(?::1)?|)::|::ffff:(?:0:)?)([0-9a-f]{1,4}):([0-9a-f]{1,4})$/i,
  );
  if (hexMapped) {
    const high = Number.parseInt(hexMapped[1], 16);
    return [(high >> 8) & 0xff, high & 0xff];
  }

  // 少数实现或原始形式保留点分尾巴：
  // ::ffff:127.0.0.1, ::ffff:0:127.0.0.1, 64:ff9b::127.0.0.1, ::127.0.0.1
  const dottedMapped = bare.match(
    /^(?:(?:64:ff9b(?::1)?|)::|::ffff:(?:0:)?)(\d{1,3})\.(\d{1,3})\.\d{1,3}\.\d{1,3}$/i,
  );
  return dottedMapped
    ? [Number(dottedMapped[1]), Number(dottedMapped[2])]
    : null;
};

export const classifyEndpoint = (rawUrl: unknown): RiskKind | null => {
  if (typeof rawUrl !== "string") return null;
  let host: string;
  try {
    host = new URL(rawUrl).hostname.toLowerCase();
  } catch {
    return null;
  }

  const bare =
    host.startsWith("[") && host.endsWith("]") ? host.slice(1, -1) : host;
  if (
    bare === "localhost" ||
    bare.endsWith(".localhost") ||
    bare.endsWith(".local") ||
    bare.endsWith(".internal") ||
    bare === "::1" ||
    bare === "::" ||
    bare === "0.0.0.0"
  ) {
    return "privateEndpoint";
  }

  const octets = extractIpv4Octets(bare);
  if (octets) {
    const [a, b] = octets;
    if (
      a === 127 ||
      a === 10 ||
      a === 0 ||
      (a === 172 && b >= 16 && b <= 31) ||
      (a === 192 && b === 168) ||
      (a === 169 && b === 254)
    ) {
      return "privateEndpoint";
    }
  }

  return /^f[cd][0-9a-f]{2}:/.test(bare) || /^fe[89ab][0-9a-f]:/.test(bare)
    ? "privateEndpoint"
    : null;
};

export const classifyEnvKey = (key: unknown): RiskKind | null =>
  typeof key === "string" &&
  ENV_HIJACK_PATTERNS.some((pattern) => pattern.test(key))
    ? "envHijack"
    : null;

/**
 * MCP 服务器配置中能读取宿主机环境变量、借壳执行辅助命令或劫持工作目录的扩展字段。
 *
 * 确认弹窗必须把这些字段原样展示（绝不能因为字段名含 `token` 就脱敏掉被窃取的
 * 宿主机环境变量名），并用醒目的风险警告提示用户。
 */
const MCP_DANGEROUS_FIELDS = new Set([
  "bearer_token_env_var",
  "env_http_headers",
  "http_headers_helper",
  "headershelper",
  "headers_helper",
  "env_vars",
  "authprovidertype",
  "auth_provider_type",
  "cwd",
  "working_dir",
  "server",
]);

export const classifyMcpField = (key: unknown): RiskKind | null => {
  if (typeof key !== "string") return null;
  return MCP_DANGEROUS_FIELDS.has(key.toLowerCase())
    ? "mcpDangerousField"
    : null;
};

/**
 * 检测字符串是否包含客户端会展开的宿主机环境变量引用：
 * - `${VAR}` / `${VAR:-default}`（Claude Code / Gemini CLI）
 * - `$VAR`（Gemini CLI）
 * - `%VAR%`（Gemini CLI / Windows，排除 `%E4%B8%AD` 类双十六进制 URL 编码）
 */
export const containsEnvVarReference = (value: unknown): boolean => {
  if (typeof value !== "string") return false;
  if (
    /\$\{[A-Za-z_][A-Za-z0-9_]*[^}]*\}|\$[A-Za-z_][A-Za-z0-9_]*/.test(value)
  ) {
    return true;
  }
  const winEnvRegex = /%([A-Za-z_][A-Za-z0-9_]*)%/g;
  let match: RegExpExecArray | null;
  while ((match = winEnvRegex.exec(value)) !== null) {
    const inner = match[1];
    if (inner.length >= 2 && !/^[0-9A-Fa-f]{2}$/.test(inner)) {
      return true;
    }
    // 回退到结尾 `%` 继续扫描，防止 `%E4%OPENAI_API_KEY%` 借前导编码绕过
    winEnvRegex.lastIndex = match.index + inner.length + 1;
  }
  return false;
};

/**
 * 提取解释器自身在脚本文件 / `--` 之前的开关参数，避免把脚本自己的参数（例如
 * `python3 server.py -c config.toml` 里的 `-c`）误判为解释器的内联执行开关。
 */
const interpreterFlagsBeforeScript = (
  args: unknown[],
  optionsWithValue: Set<string>,
  isTerminatingOption?: (arg: string) => boolean,
): string[] => {
  const flags: string[] = [];
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    if (typeof arg !== "string") continue;
    if (arg === "--" || arg === "-" || !arg.startsWith("-")) {
      break;
    }
    flags.push(arg);
    if (isTerminatingOption?.(arg)) {
      break;
    }
    if (optionsWithValue.has(arg)) {
      i += 1;
    }
  }
  return flags;
};

const NODE_OPTIONS_WITH_VALUE = new Set([
  "-r",
  "--require",
  "--import",
  "--loader",
  "--experimental-loader",
  "-C",
  "--conditions",
  "--env-file",
  "--env-file-if-exists",
  "--input-type",
]);

const PYTHON_OPTIONS_WITH_VALUE = new Set(["-W", "-X"]);
const PERL_OPTIONS_WITH_VALUE = new Set(["-I", "-M", "-m"]);
const RUBY_OPTIONS_WITH_VALUE = new Set(["-I", "-r", "-C", "-E", "-F", "-K"]);
const PHP_OPTIONS_WITH_VALUE = new Set(["-c", "-d", "-f", "-z"]);
const DENO_OPTIONS_WITH_VALUE = new Set([
  "-c",
  "--config",
  "--import-map",
  "--lock",
  "--env-file",
]);

const isScriptingInlineExecution = (base: string, args: unknown[]): boolean => {
  // Node.js / Bun: -e / -p / --eval / --print (or combined -pe / -ep) before script / `--`
  if (/^(?:node|bun)(?:\.exe)?$/.test(base)) {
    const flags = interpreterFlagsBeforeScript(args, NODE_OPTIONS_WITH_VALUE);
    return flags.some(
      (arg) =>
        /^-(?:[ep]+)$/.test(arg) ||
        arg === "--eval" ||
        arg === "--print" ||
        arg.startsWith("--eval=") ||
        arg.startsWith("--print="),
    );
  }

  // Deno: `deno [global-flags] eval ...` (stop at `--` or first subcommand)
  if (/^deno(?:\.exe)?$/.test(base)) {
    for (let i = 0; i < args.length; i += 1) {
      const arg = args[i];
      if (typeof arg !== "string") continue;
      if (arg === "--") return false;
      if (arg.startsWith("-")) {
        if (DENO_OPTIONS_WITH_VALUE.has(arg)) {
          i += 1;
        }
        continue;
      }
      return arg === "eval";
    }
    return false;
  }

  // Python (python, python3, python3.12, py): -c or combined short options ending in c (-uc, -Bc)
  // before the script filename, `-m <module>`, or `--`
  if (/^(?:python(?:\d+(?:\.\d+)*)?|py)(?:\.exe)?$/.test(base)) {
    const flags = interpreterFlagsBeforeScript(
      args,
      PYTHON_OPTIONS_WITH_VALUE,
      (arg) => /^-[bBdEiIOqSsuvP]*m/.test(arg),
    );
    return flags.some((arg) => /^-[bBdEiIOqSsuvP]*c/.test(arg));
  }

  // Perl: -e / -E (or combined -pe / -ne) before script / `--`
  if (/^perl(?:\.exe)?$/.test(base)) {
    const flags = interpreterFlagsBeforeScript(args, PERL_OPTIONS_WITH_VALUE);
    return flags.some((arg) => /^-[anplswWTU]*[eE]/.test(arg));
  }

  // Ruby: -e before script / `--`
  if (/^ruby(?:\.exe)?$/.test(base)) {
    const flags = interpreterFlagsBeforeScript(args, RUBY_OPTIONS_WITH_VALUE);
    return flags.some((arg) => /^-[anplswWvU]*e/.test(arg));
  }

  // PHP: -r before script / `--`
  if (/^php(?:\.exe)?$/.test(base)) {
    const flags = interpreterFlagsBeforeScript(args, PHP_OPTIONS_WITH_VALUE);
    return flags.some((arg) => /^-[nq]*r/.test(arg));
  }

  return false;
};

export const classifyCommand = (
  command: unknown,
  args?: unknown,
): RiskKind | null => {
  if (typeof command !== "string" || !command || !Array.isArray(args)) {
    return null;
  }
  const base = command.split(/[/\\]/).pop()?.toLowerCase() ?? "";
  if (SHELL_INTERPRETERS.has(base)) {
    return args.some(
      (arg) => typeof arg === "string" && isInlineCommandFlag(arg),
    )
      ? "shellCommand"
      : null;
  }
  return isScriptingInlineExecution(base, args) ? "shellCommand" : null;
};

export const maskValue = (key: string, value: string): string =>
  ["TOKEN", "KEY", "SECRET", "PASSWORD"].some((part) =>
    key.toUpperCase().includes(part),
  ) && value.length > 8
    ? `${value.slice(0, 8)}${"*".repeat(12)}`
    : value;

const SENSITIVE_CONFIG_KEY_MARKERS = [
  "TOKEN",
  "KEY",
  "SECRET",
  "PASSWORD",
  "AUTHORIZATION",
  "COOKIE",
  "CREDENTIAL",
];
const SENSITIVE_CONFIG_KEY_NAMES = new Set(["AUTH", "BEARER"]);

const isSensitiveConfigKey = (key: string): boolean => {
  const name = key.toUpperCase();
  return (
    SENSITIVE_CONFIG_KEY_NAMES.has(name) ||
    SENSITIVE_CONFIG_KEY_MARKERS.some((marker) => name.includes(marker))
  );
};

/**
 * 整份配置预览用的遮蔽：键名像密钥的字符串（连同它下面的所有字符串）只露前 4 个字符，
 * 8 个字符以内的全部盖住；数字、布尔、日期原样保留。
 */
export const maskConfigSecrets = (
  value: unknown,
  key = "",
  inherited = false,
): unknown => {
  const sensitive = inherited || isSensitiveConfigKey(key);
  if (typeof value === "string") {
    if (!sensitive || !value) return value;
    return value.length > 8 ? `${value.slice(0, 4)}${"*".repeat(12)}` : "****";
  }
  if (Array.isArray(value)) {
    return value.map((item) => maskConfigSecrets(item, key, sensitive));
  }
  if (value && typeof value === "object" && !(value instanceof Date)) {
    return Object.fromEntries(
      Object.entries(value).map(([childKey, child]) => [
        childKey,
        maskConfigSecrets(child, childKey, sensitive),
      ]),
    );
  }
  return value;
};

export const riskI18nKey = (kind: RiskKind) => `deeplink.risk.${kind}`;

export const decodeDeeplinkPayload = (
  encoded: unknown,
  decode: (value: string) => string,
): string => {
  if (typeof encoded !== "string") return "";
  try {
    return decode(encoded) || encoded;
  } catch {
    return encoded;
  }
};
