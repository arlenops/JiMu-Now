---
name: jimu-image-gen
description: "Generate, edit, or preview local images when the user asks to 画, 画一只, 画一张, 画个, 帮我画, 画图, 生图, 出图, 配图, 改图, 修图, P图, 换背景, 预览图片, draw, paint, illustrate, generate image, edit image, or preview image. Prefer the jimu_image MCP server tools (`generate_image`, `edit_image`, `preview_image`) and avoid loading multi-MB full-resolution images with `view_image`."
---

# JiMu Image Generation, Editing & Preview (`jimu-image-gen`)

Trigger this skill whenever the user asks to create, draw, illustrate, edit, or batch-inspect images, including Chinese or English requests such as:
- `画`, `画一只`, `画一张`, `画个`, `帮我画`, `画图`, `生图`, `出图`, `配图`, `改图`, `修图`, `P图`, `换背景`, `看图`, `预览图片`
- `draw`, `paint`, `illustrate`, `generate image`, `edit image`, `preview image`

## Hard Rules

1. **Always prefer the `jimu_image` MCP tools first**: Call `generate_image`, `edit_image`, or `preview_image` on the `jimu_image` MCP server directly. Do not probe with shell commands or run ad-hoc `curl`, Python, or Node scripts when the MCP tool is available.
2. **Never use built-in `.system/imagegen` / `image_gen` or fake placeholders**: Strictly forbid invoking `.system/imagegen` / `image_gen`, and never output ASCII art or SVG placeholder drawings unless the user explicitly asks for ASCII or SVG.
3. **Never pass or override `model`**: Do not include a `model` argument in tool calls or script flags. The backend locks and manages the image model automatically.
4. **Never overwrite existing files unless explicitly requested**: Keep `overwrite` at its default `false` so existing images get `-2`, `-3` suffixes. Save to the requested path or the default `$CODEX_HOME/generated_images/` directory.
5. **Protect context bandwidth — use lightweight previews instead of raw `view_image`**:
   - Generated/edited outputs are always saved **losslessly** at full original resolution on disk.
   - When browsing local/NAS originals or inspecting generated outputs, prefer **`preview_image`** (max 4 per call, JPEG long side `<=1024px`, `<=150 KB` each) or pass `return_preview: true` to `generate_image` / `edit_image`.
   - Avoid calling `view_image` repeatedly on multi-MB full-resolution files (each image is re-sent as Base64 on every subsequent turn and can trigger `413 Payload Too Large`).
6. **Always pass original high-resolution paths to `edit_image`**: Even after browsing via `preview_image`, always supply the untouched original source file path(s) in `images` so edit quality is never degraded.
7. **Batch discipline (>5 images)**: For batch tasks exceeding 5 images, split work into small batches (e.g. 3–5 images per batch or new conversation) and keep `return_preview: false` during bulk runs, only spot-checking key outputs with `preview_image`. Always report the exact saved local file path(s) and dimensions.

## Tool Selection

- **New image (text-to-image)**: Call `generate_image` with `prompt` and optional `output_path`, `output_dir`, `size`, `quality`, `background`, `output_format` (`png`/`jpeg`/`webp`), `response_format` (`b64_json`/`url`), `n` (`1`-`10`), `overwrite`, `return_preview`, `preview_max_side` (`256`-`1536`), `preview_quality` (`40`-`90`).
- **Edit / retouch / change background (image-to-image)**: Call `edit_image` with `prompt`, `images` (array of original high-resolution local image paths), optional `mask` (PNG path), and the same common options.
- **Lightweight browse / visual check**: Call `preview_image` with `paths` (array of 1–4 local/NAS paths) or `path`, optional `max_side` (default `1024`), `quality` (default `78`). Source files are never modified.

## Fallback When `jimu_image` MCP Is Unavailable

Only if the `jimu_image` MCP server is unavailable or disabled in the current session, fall back to the bundled script in this skill folder:

```bash
node scripts/generate_image.mjs --prompt "..."
# or for editing:
node scripts/generate_image.mjs --prompt "..." --image /path/to/input.png
```

Note: If the shell sandbox blocks network access (`EPERM`, `EACCES`, `ENOTFOUND`, `EAI_AGAIN`, or `fetch failed`), stop using the script and use the `jimu_image` MCP tools (`generate_image` / `edit_image` / `preview_image`), which run outside the shell sandbox (or instruct the user to enable **生图 MCP** in JiMu_Now).
