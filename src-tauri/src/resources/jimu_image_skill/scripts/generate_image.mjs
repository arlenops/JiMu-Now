#!/usr/bin/env node
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const FIXED_IMAGE_MODEL = "chatgpt-image";
const IMAGE_MCP_CONFIG_FILENAME = "codex-image-mcp.json";
const DEFAULT_JIMU_IMAGE_BASE_URL = "https://api.jimu88.com/v1";
const LOOPBACK_API_KEY_PLACEHOLDER = "jimu-local-proxy";
const DEFAULT_OPENAI_BASE_URL = "https://api.openai.com/v1";

function expandTilde(raw) {
  const trimmed = String(raw || "").trim();
  if (trimmed === "~") return os.homedir();
  if (trimmed.startsWith("~/") || trimmed.startsWith("~\\")) {
    return path.join(os.homedir(), trimmed.slice(2));
  }
  return trimmed;
}

function normalizeOptStr(raw) {
  if (typeof raw !== "string") return null;
  const trimmed = raw.trim();
  return trimmed ? trimmed : null;
}

function resolveCodexHomeDir() {
  const envHome = (process.env.CODEX_HOME || "").trim();
  if (envHome) return path.resolve(expandTilde(envHome));
  return path.join(os.homedir(), ".codex");
}

function resolveImageConfigPath() {
  const envCfg = (process.env.JIMU_IMAGE_CONFIG_PATH || "").trim();
  if (envCfg) return path.resolve(expandTilde(envCfg));
  const testHome = (process.env.CC_SWITCH_TEST_HOME || "").trim();
  const baseHome = testHome ? path.resolve(expandTilde(testHome)) : os.homedir();
  return path.join(baseHome, ".jimu-now", IMAGE_MCP_CONFIG_FILENAME);
}

function loadStoredImageMcpConfig() {
  const cfgPath = resolveImageConfigPath();
  if (!fs.existsSync(cfgPath)) {
    return { cfgPath, stored: null };
  }
  const text = fs.readFileSync(cfgPath, "utf8");
  if (!text.trim()) {
    return { cfgPath, stored: null };
  }
  try {
    return { cfgPath, stored: JSON.parse(text) };
  } catch (err) {
    throw new Error(`Failed to parse image MCP config '${cfgPath}': ${err?.message || String(err)}`);
  }
}

function resolveImageModel(configuredModel = null) {
  const override = (process.env.JIMU_IMAGE_MODEL || "").trim();
  if (override) return override;
  const configured = normalizeOptStr(configuredModel);
  if (configured) return configured;
  return FIXED_IMAGE_MODEL;
}

function pushUrlPasswordSecret(rawUrl, secrets) {
  try {
    const parsedRaw = new URL(String(rawUrl || "").trim());
    if (parsedRaw.password) secrets.push(parsedRaw.password);
  } catch {
    // handled in normalizeBaseUrl
  }
}

function lookupJimuKeyInSessionFile(configPath, keyId) {
  try {
    const sessionPath = path.join(path.dirname(configPath), "jimu-account.json");
    if (!fs.existsSync(sessionPath)) return null;
    const raw = JSON.parse(fs.readFileSync(sessionPath, "utf8"));
    const keys = Array.isArray(raw?.cachedKeys) ? raw.cachedKeys : [];
    const hit = keys.find((entry) => entry && entry.id === keyId);
    return normalizeOptStr(hit?.key);
  } catch {
    return null;
  }
}

function stripTomlComment(line) {
  let quote = null;
  let escaped = false;
  for (let i = 0; i < line.length; i += 1) {
    const ch = line[i];
    if (escaped) {
      escaped = false;
      continue;
    }
    if (quote === '"' && ch === "\\") {
      escaped = true;
      continue;
    }
    if (quote) {
      if (ch === quote) quote = null;
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
      continue;
    }
    if (ch === "#") {
      return line.slice(0, i);
    }
  }
  return line;
}

function parseTomlStringValue(raw) {
  const s = raw.trim();
  if (s.startsWith('"') && s.endsWith('"') && s.length >= 2) {
    return s
      .slice(1, -1)
      .replace(/\\"/g, '"')
      .replace(/\\\\/g, "\\")
      .replace(/\\n/g, "\n")
      .replace(/\\t/g, "\t");
  }
  if (s.startsWith("'") && s.endsWith("'") && s.length >= 2) {
    return s.slice(1, -1);
  }
  return null;
}

function splitSectionPath(header) {
  const parts = [];
  let cur = "";
  let quote = null;
  for (let i = 0; i < header.length; i += 1) {
    const ch = header[i];
    if (quote) {
      if (ch === quote) {
        quote = null;
      } else {
        cur += ch;
      }
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
    } else if (ch === ".") {
      parts.push(cur.trim());
      cur = "";
    } else {
      cur += ch;
    }
  }
  if (cur.trim()) parts.push(cur.trim());
  return parts;
}

function parseMinimalCodexToml(text) {
  const result = {
    top: {},
    modelProviders: {},
  };
  let currentSection = [];

  for (const rawLine of text.split(/\r?\n/)) {
    const clean = stripTomlComment(rawLine).trim();
    if (!clean) continue;

    if (clean.startsWith("[") && clean.endsWith("]")) {
      const inner = clean.slice(1, -1).trim();
      currentSection = splitSectionPath(inner);
      continue;
    }

    const eqIdx = clean.indexOf("=");
    if (eqIdx === -1) continue;
    const key = clean.slice(0, eqIdx).trim().replace(/^["']|["']$/g, "");
    const rawVal = clean.slice(eqIdx + 1).trim();
    const strVal = parseTomlStringValue(rawVal);
    if (strVal === null) continue;

    if (currentSection.length === 0) {
      result.top[key] = strVal;
    } else if (
      currentSection.length === 2 &&
      currentSection[0] === "model_providers"
    ) {
      const providerId = currentSection[1];
      if (!result.modelProviders[providerId]) {
        result.modelProviders[providerId] = {};
      }
      result.modelProviders[providerId][key] = strVal;
    }
  }

  return result;
}

function isLoopbackHost(hostname) {
  const bare = String(hostname || "")
    .replace(/^\[|\]$/g, "")
    .toLowerCase();
  if (bare === "localhost" || bare === "::1") return true;
  if (/^127\.\d+\.\d+\.\d+$/.test(bare)) return true;
  return false;
}

function normalizeBaseUrl(raw) {
  let parsed;
  try {
    parsed = new URL(String(raw || "").trim());
  } catch (err) {
    throw new Error(`Invalid base_url: ${err.message}`);
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    throw new Error("Invalid base_url: expected http or https URL");
  }

  const loopback = isLoopbackHost(parsed.hostname);
  let p = parsed.pathname.replace(/\/+$/, "");

  const suffixes = [
    "/responses/compact",
    "/responses",
    "/chat/completions",
    "/images/generations",
    "/images/edits",
    "/images",
  ];
  const lower = p.toLowerCase();
  for (const suffix of suffixes) {
    if (lower.endsWith(suffix)) {
      p = p.slice(0, p.length - suffix.length);
      break;
    }
  }
  p = p.replace(/\/+$/, "");
  if (!p || p === "/") {
    p = "/v1";
  }

  const genUrl = new URL(parsed.toString());
  genUrl.pathname = `${p}/images/generations`;

  const editUrl = new URL(parsed.toString());
  editUrl.pathname = `${p}/images/edits`;

  return {
    generationsUrl: genUrl.toString(),
    editsUrl: editUrl.toString(),
    loopback,
  };
}

function sanitizeText(text, secrets) {
  const unique = [...new Set(secrets.map((s) => String(s || "").trim()))]
    .filter((s) => s && s !== LOOPBACK_API_KEY_PLACEHOLDER)
    .sort((a, b) => b.length - a.length);
  let out = String(text || "");
  for (const secret of unique) {
    out = out.split(secret).join("[REDACTED]");
  }
  return out;
}

function resolveRuntimeConfig() {
  const codexHome = resolveCodexHomeDir();
  const secrets = [];

  try {
    const { cfgPath, stored } = loadStoredImageMcpConfig();
    const model = resolveImageModel(stored?.model);

    if (stored && stored.authSource === "jimu_key") {
      const rawBaseUrl = normalizeOptStr(stored.baseUrl) || DEFAULT_JIMU_IMAGE_BASE_URL;
      pushUrlPasswordSecret(rawBaseUrl, secrets);

      const resolvedKey =
        normalizeOptStr(stored.apiKey) ||
        (Number.isInteger(stored.jimuKeyId)
          ? lookupJimuKeyInSessionFile(cfgPath, stored.jimuKeyId)
          : null);

      const { generationsUrl, editsUrl, loopback } = normalizeBaseUrl(rawBaseUrl);
      const apiKey = resolvedKey || (loopback ? LOOPBACK_API_KEY_PLACEHOLDER : null);
      if (!apiKey) {
        throw new Error(
          "JiMu image key is missing in image MCP configuration; please re-select your image group key in JiMu_Now",
        );
      }
      if (apiKey !== LOOPBACK_API_KEY_PLACEHOLDER) {
        secrets.push(apiKey);
      }
      return { codexHome, generationsUrl, editsUrl, apiKey, model, secrets };
    }

    if (stored && stored.authSource === "custom") {
      const configuredKey = normalizeOptStr(stored.apiKey);
      if (configuredKey) secrets.push(configuredKey);

      const rawBaseUrl = normalizeOptStr(stored.baseUrl);
      if (!rawBaseUrl) {
        throw new Error("Custom image Base URL is empty in image MCP configuration");
      }
      pushUrlPasswordSecret(rawBaseUrl, secrets);

      const { generationsUrl, editsUrl, loopback } = normalizeBaseUrl(rawBaseUrl);
      const apiKey = configuredKey || (loopback ? LOOPBACK_API_KEY_PLACEHOLDER : null);
      if (!apiKey) {
        throw new Error("Custom image API key is empty in image MCP configuration");
      }
      if (apiKey !== LOOPBACK_API_KEY_PLACEHOLDER && !secrets.includes(apiKey)) {
        secrets.push(apiKey);
      }
      return { codexHome, generationsUrl, editsUrl, apiKey, model, secrets };
    }

    if (process.env.OPENAI_API_KEY && process.env.OPENAI_API_KEY.trim()) {
      secrets.push(process.env.OPENAI_API_KEY.trim());
    }

    let parsedToml = { top: {}, modelProviders: {} };
    const configPath = path.join(codexHome, "config.toml");
    if (fs.existsSync(configPath)) {
      const content = fs.readFileSync(configPath, "utf8");
      parsedToml = parseMinimalCodexToml(content);
    }

    const activeProviderId = (parsedToml.top.model_provider || "").trim() || null;
    const providerTbl = activeProviderId
      ? parsedToml.modelProviders[activeProviderId] || null
      : null;

    for (const tbl of [providerTbl, parsedToml.top]) {
      if (!tbl) continue;
      if (tbl.experimental_bearer_token && tbl.experimental_bearer_token.trim()) {
        secrets.push(tbl.experimental_bearer_token.trim());
      }
      if (tbl.env_key && tbl.env_key.trim()) {
        const val = (process.env[tbl.env_key.trim()] || "").trim();
        if (val) secrets.push(val);
      }
    }

    let authOpenAiKey = null;
    const authPath = path.join(codexHome, "auth.json");
    if (fs.existsSync(authPath)) {
      try {
        const authJson = JSON.parse(fs.readFileSync(authPath, "utf8"));
        if (
          typeof authJson?.OPENAI_API_KEY === "string" &&
          authJson.OPENAI_API_KEY.trim()
        ) {
          authOpenAiKey = authJson.OPENAI_API_KEY.trim();
          secrets.push(authOpenAiKey);
        }
      } catch {
        throw new Error("Failed to parse Codex auth.json");
      }
    }

    const rawBaseUrl =
      (providerTbl?.base_url || "").trim() ||
      (parsedToml.top.base_url || "").trim() ||
      (!activeProviderId || activeProviderId === "openai"
        ? (parsedToml.top.openai_base_url || "").trim()
        : "") ||
      (process.env.OPENAI_BASE_URL || "").trim() ||
      DEFAULT_OPENAI_BASE_URL;

    pushUrlPasswordSecret(rawBaseUrl, secrets);

    const { generationsUrl, editsUrl, loopback } = normalizeBaseUrl(rawBaseUrl);

    const bearerToken =
      (providerTbl?.experimental_bearer_token || "").trim() ||
      (parsedToml.top.experimental_bearer_token || "").trim() ||
      null;

    const envKeyName =
      (providerTbl?.env_key || "").trim() ||
      (parsedToml.top.env_key || "").trim() ||
      null;
    const envKeyToken = envKeyName
      ? (process.env[envKeyName] || "").trim() || null
      : null;

    const envOpenAiKey = (process.env.OPENAI_API_KEY || "").trim() || null;

    const apiKey =
      bearerToken ||
      envKeyToken ||
      authOpenAiKey ||
      envOpenAiKey ||
      (loopback ? LOOPBACK_API_KEY_PLACEHOLDER : null);

    if (!apiKey) {
      throw new Error(
        "No API key found in Codex config.toml, auth.json, or OPENAI_API_KEY environment variable",
      );
    }
    if (apiKey !== LOOPBACK_API_KEY_PLACEHOLDER) {
      secrets.push(apiKey);
    }

    return { codexHome, generationsUrl, editsUrl, apiKey, model, secrets };
  } catch (err) {
    throw new Error(sanitizeText(err?.message || String(err), secrets));
  }
}

function detectImageFormat(buf) {
  if (
    buf.length >= 8 &&
    buf[0] === 0x89 &&
    buf[1] === 0x50 &&
    buf[2] === 0x4e &&
    buf[3] === 0x47 &&
    buf[4] === 0x0d &&
    buf[5] === 0x0a &&
    buf[6] === 0x1a &&
    buf[7] === 0x0a
  ) {
    return { format: "png", ext: "png", mime: "image/png" };
  }
  if (buf.length >= 3 && buf[0] === 0xff && buf[1] === 0xd8 && buf[2] === 0xff) {
    return { format: "jpeg", ext: "jpg", mime: "image/jpeg" };
  }
  if (
    buf.length >= 12 &&
    buf.subarray(0, 4).toString("ascii") === "RIFF" &&
    buf.subarray(8, 12).toString("ascii") === "WEBP"
  ) {
    return { format: "webp", ext: "webp", mime: "image/webp" };
  }
  return null;
}

function isDirWritable(dir) {
  try {
    const stat = fs.statSync(dir);
    if (!stat.isDirectory()) return false;
    const probe = path.join(
      dir,
      `.jimu-probe-${process.pid}-${crypto.randomBytes(4).toString("hex")}`,
    );
    fs.writeFileSync(probe, "");
    fs.unlinkSync(probe);
    return true;
  } catch {
    return false;
  }
}

function resolveRelativeBase(defaultDir) {
  try {
    const cwd = process.cwd();
    if (isDirWritable(cwd)) return cwd;
  } catch {
    // ignore
  }
  return defaultDir;
}

function resolveOutputDir(outputDir, defaultDir) {
  if (!outputDir) return defaultDir;
  const expanded = expandTilde(outputDir);
  if (path.isAbsolute(expanded)) return expanded;
  return path.join(resolveRelativeBase(defaultDir), expanded);
}

function resolveTargetPath({
  outputPath,
  outputDir,
  codexHome,
  batchTag,
  index,
  overwrite,
  actualExt,
  usedPaths,
}) {
  const defaultDir = path.join(codexHome, "generated_images");
  let dir;
  let stem;

  if (outputPath) {
    const expanded = expandTilde(outputPath);
    const looksLikeDir =
      outputPath.endsWith("/") ||
      outputPath.endsWith("\\") ||
      (fs.existsSync(expanded) && fs.statSync(expanded).isDirectory());

    if (looksLikeDir) {
      dir = path.isAbsolute(expanded)
        ? expanded
        : path.join(
            outputDir
              ? resolveOutputDir(outputDir, defaultDir)
              : resolveRelativeBase(defaultDir),
            expanded,
          );
      stem = batchTag;
    } else {
      const resolvedFile = path.isAbsolute(expanded)
        ? expanded
        : path.join(
            outputDir
              ? resolveOutputDir(outputDir, defaultDir)
              : resolveRelativeBase(defaultDir),
            expanded,
          );
      dir = path.dirname(resolvedFile) || defaultDir;
      const baseName = path.basename(resolvedFile) || batchTag;
      const ext = path.extname(resolvedFile);
      if (/^\.(png|jpe?g|webp)$/i.test(ext)) {
        stem = path.basename(resolvedFile, ext) || batchTag;
      } else {
        stem = baseName;
      }
    }
  } else {
    dir = resolveOutputDir(outputDir, defaultDir);
    stem = batchTag;
  }

  let chosen;
  if (index === 0) {
    const first = path.join(dir, `${stem}.${actualExt}`);
    if ((overwrite || !fs.existsSync(first)) && !usedPaths.has(first)) {
      chosen = first;
    } else {
      let k = 2;
      while (true) {
        const candidate = path.join(dir, `${stem}-${k}.${actualExt}`);
        if (!fs.existsSync(candidate) && !usedPaths.has(candidate)) {
          chosen = candidate;
          break;
        }
        k += 1;
      }
    }
  } else {
    let k = index + 1;
    while (true) {
      const candidate = path.join(dir, `${stem}-${k}.${actualExt}`);
      if ((overwrite || !fs.existsSync(candidate)) && !usedPaths.has(candidate)) {
        chosen = candidate;
        break;
      }
      k += 1;
    }
  }

  usedPaths.add(chosen);
  return chosen;
}

function decodeBase64OrDataUrl(raw) {
  const trimmed = String(raw || "").trim();
  if (trimmed.startsWith("data:")) {
    const commaIdx = trimmed.indexOf(",");
    if (commaIdx === -1) {
      throw new Error("Malformed data URL: missing comma separator");
    }
    const meta = trimmed.slice(5, commaIdx).toLowerCase();
    if (!meta.includes(";base64")) {
      throw new Error("Unsupported data URL encoding: expected base64");
    }
    const payload = trimmed.slice(commaIdx + 1).replace(/\s+/g, "");
    return Buffer.from(payload, "base64");
  }
  return Buffer.from(trimmed.replace(/\s+/g, ""), "base64");
}

function isSandboxOrNetworkBlock(err) {
  const codes = new Set(["EPERM", "EACCES", "ENOTFOUND", "EAI_AGAIN"]);
  const code = err?.code || err?.cause?.code;
  if (code && codes.has(String(code).toUpperCase())) return true;
  const msg = String(err?.message || err || "");
  if (/fetch failed/i.test(msg)) return true;
  for (const c of codes) {
    if (msg.includes(c)) return true;
  }
  return false;
}

function parseArgs(argv) {
  const opts = {
    prompt: "",
    images: [],
    mask: null,
    outputPath: null,
    outputDir: null,
    size: null,
    quality: null,
    background: null,
    outputFormat: null,
    responseFormat: null,
    n: null,
    overwrite: false,
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "-h" || arg === "--help") {
      console.log(
        "Usage: generate_image.mjs --prompt <text> [--image <path> ...] [--mask <png>] [--output-path <path>] [--output-dir <dir>] [--size <size>] [--quality <q>] [--background <bg>] [--output-format png|jpeg|webp] [--response-format b64_json|url] [--n 1-10] [--overwrite]",
      );
      process.exit(0);
    }
    const next = () => {
      if (i + 1 >= argv.length) {
        throw new Error(`Missing value for ${arg}`);
      }
      i += 1;
      return argv[i];
    };

    switch (arg) {
      case "--prompt":
      case "-p":
        opts.prompt = next();
        break;
      case "--image":
        opts.images.push(next());
        break;
      case "--images":
        for (const item of next().split(",")) {
          if (item.trim()) opts.images.push(item.trim());
        }
        break;
      case "--mask":
        opts.mask = next();
        break;
      case "--output-path":
      case "--output":
      case "-o":
        opts.outputPath = next();
        break;
      case "--output-dir":
        opts.outputDir = next();
        break;
      case "--size":
        opts.size = next();
        break;
      case "--quality":
        opts.quality = next();
        break;
      case "--background":
        opts.background = next();
        break;
      case "--output-format":
        opts.outputFormat = next().trim().toLowerCase();
        break;
      case "--response-format":
        opts.responseFormat = next().trim().toLowerCase();
        break;
      case "--n":
        opts.n = Number.parseInt(next(), 10);
        break;
      case "--overwrite":
        if (i + 1 < argv.length && (argv[i + 1] === "true" || argv[i + 1] === "false")) {
          opts.overwrite = next() === "true";
        } else {
          opts.overwrite = true;
        }
        break;
      case "--model":
        // Intentionally ignored: server/script enforces locked model
        next();
        break;
      default:
        if (!arg.startsWith("-") && !opts.prompt) {
          opts.prompt = arg;
        }
        break;
    }
  }

  if (!opts.prompt || !opts.prompt.trim()) {
    throw new Error("Missing required --prompt argument");
  }
  opts.prompt = opts.prompt.trim();
  if (opts.n !== null && (!Number.isInteger(opts.n) || opts.n < 1 || opts.n > 10)) {
    throw new Error(`Invalid --n '${opts.n}': expected integer 1-10`);
  }
  if (opts.outputFormat === "jpg") opts.outputFormat = "jpeg";
  if (opts.outputFormat && !["png", "jpeg", "webp"].includes(opts.outputFormat)) {
    throw new Error(`Invalid --output-format '${opts.outputFormat}': expected png, jpeg, or webp`);
  }
  if (opts.responseFormat && !["b64_json", "url"].includes(opts.responseFormat)) {
    throw new Error(`Invalid --response-format '${opts.responseFormat}': expected b64_json or url`);
  }

  return opts;
}

async function main() {
  let secrets = [];
  try {
    const opts = parseArgs(process.argv.slice(2));
    const cfg = resolveRuntimeConfig();
    secrets = cfg.secrets;
    const model = cfg.model;

    let response;
    if (opts.images.length > 0) {
      const form = new FormData();
      form.append("model", model);
      form.append("prompt", opts.prompt);
      if (opts.n !== null) form.append("n", String(opts.n));
      if (opts.size) form.append("size", opts.size);
      if (opts.quality) form.append("quality", opts.quality);
      if (opts.background) form.append("background", opts.background);
      if (opts.outputFormat) form.append("output_format", opts.outputFormat);
      if (opts.responseFormat) form.append("response_format", opts.responseFormat);

      const fieldName = opts.images.length === 1 ? "image" : "image[]";
      for (const rawPath of opts.images) {
        const imgPath = expandTilde(rawPath);
        const bytes = fs.readFileSync(imgPath);
        const fmt = detectImageFormat(bytes);
        if (!fmt) {
          throw new Error(`Unsupported image format for '${imgPath}': expected PNG, JPEG, or WEBP`);
        }
        const filename = path.basename(imgPath) || `image.${fmt.ext}`;
        form.append(fieldName, new Blob([bytes], { type: fmt.mime }), filename);
      }

      if (opts.mask) {
        const maskPath = expandTilde(opts.mask);
        const maskBytes = fs.readFileSync(maskPath);
        const fmt = detectImageFormat(maskBytes);
        if (!fmt || fmt.format !== "png") {
          throw new Error(`Mask image '${maskPath}' must be PNG`);
        }
        form.append(
          "mask",
          new Blob([maskBytes], { type: "image/png" }),
          path.basename(maskPath) || "mask.png",
        );
      }

      response = await fetch(cfg.editsUrl, {
        method: "POST",
        headers: { Authorization: `Bearer ${cfg.apiKey}` },
        body: form,
      });
    } else {
      const payload = { model, prompt: opts.prompt };
      if (opts.n !== null) payload.n = opts.n;
      if (opts.size) payload.size = opts.size;
      if (opts.quality) payload.quality = opts.quality;
      if (opts.background) payload.background = opts.background;
      if (opts.outputFormat) payload.output_format = opts.outputFormat;
      if (opts.responseFormat) payload.response_format = opts.responseFormat;

      response = await fetch(cfg.generationsUrl, {
        method: "POST",
        headers: {
          Authorization: `Bearer ${cfg.apiKey}`,
          "Content-Type": "application/json",
        },
        body: JSON.stringify(payload),
      });
    }

    const rawText = await response.text();
    if (!response.ok) {
      throw new Error(`Images API returned HTTP ${response.status}: ${rawText.slice(0, 2000)}`);
    }

    const parsed = JSON.parse(rawText);
    const items = Array.isArray(parsed?.data) ? parsed.data : [];
    if (items.length === 0) {
      throw new Error(`Images API response missing non-empty 'data' array`);
    }

    const batchTag = `image-${Date.now()}-${crypto.randomBytes(3).toString("hex")}`;
    const usedPaths = new Set();
    const files = [];
    const revisedPrompts = [];

    for (let index = 0; index < items.length; index += 1) {
      const item = items[index];
      if (typeof item?.revised_prompt === "string" && item.revised_prompt.trim()) {
        revisedPrompts.push(item.revised_prompt.trim());
      }

      let bytes;
      if (typeof item?.b64_json === "string" && item.b64_json.trim()) {
        bytes = decodeBase64OrDataUrl(item.b64_json);
      } else if (typeof item?.url === "string" && item.url.trim()) {
        const u = item.url.trim();
        if (u.startsWith("data:")) {
          bytes = decodeBase64OrDataUrl(u);
        } else {
          const dl = await fetch(u);
          if (!dl.ok) {
            throw new Error(`Downloading image returned HTTP ${dl.status}`);
          }
          bytes = Buffer.from(await dl.arrayBuffer());
        }
      } else {
        throw new Error("Images API data item contains neither 'b64_json' nor 'url'");
      }

      const detected = detectImageFormat(bytes);
      const fallbackFmt =
        opts.outputFormat === "jpeg"
          ? { format: "jpeg", ext: "jpg" }
          : opts.outputFormat === "webp"
            ? { format: "webp", ext: "webp" }
            : { format: "png", ext: "png" };
      const actual = detected || fallbackFmt;

      const targetPath = resolveTargetPath({
        outputPath: opts.outputPath,
        outputDir: opts.outputDir,
        codexHome: cfg.codexHome,
        batchTag,
        index,
        overwrite: opts.overwrite,
        actualExt: actual.ext,
        usedPaths,
      });

      fs.mkdirSync(path.dirname(targetPath), { recursive: true });
      fs.writeFileSync(targetPath, bytes);
      files.push({ path: targetPath, format: actual.format, bytes: bytes.length });
    }

    console.log(
      JSON.stringify(
        {
          model,
          files,
          revisedPrompts,
          instruction:
            "Images saved locally. Immediately call view_image on each returned file path to inspect and show the image(s) to the user, and report the exact local file path(s).",
        },
        null,
        2,
      ),
    );
  } catch (err) {
    const safeMsg = sanitizeText(err?.message || String(err), secrets);
    if (isSandboxOrNetworkBlock(err)) {
      console.error(
        `${safeMsg}\n\n[jimu-image] Network/sandbox blocked direct script execution. Use the \`jimu_image\` MCP tool (\`generate_image\` or \`edit_image\`) directly instead, which runs outside the shell sandbox.`,
      );
    } else {
      console.error(safeMsg);
    }
    process.exit(1);
  }
}

main();
