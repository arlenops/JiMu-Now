---
name: jimu-image-gen
description: "Generate or edit images when the user asks to 画, 画一只, 画一张, 画个, 帮我画, 画图, 生图, 出图, 配图, 改图, 修图, P图, 换背景, draw, paint, illustrate, generate image, or edit image. Prefer the jimu_image MCP server tools (`generate_image` / `edit_image`) and call `view_image` immediately on the saved file."
---

# JiMu Image Generation & Editing (`jimu-image-gen`)

Trigger this skill whenever the user asks to create, draw, illustrate, or edit images, including Chinese or English requests such as:
- `画`, `画一只`, `画一张`, `画个`, `帮我画`, `画图`, `生图`, `出图`, `配图`, `改图`, `修图`, `P图`, `换背景`
- `draw`, `paint`, `illustrate`, `generate image`, `edit image`

## Hard Rules

1. **Always prefer the `jimu_image` MCP tools first**: Call `mcp__jimu_image__generate_image` (or `generate_image` / `edit_image` on the `jimu_image` MCP server) directly. Do not probe with shell commands or run ad-hoc `curl`, Python, or Node scripts when the MCP tool is available.
2. **Never use built-in `.system/imagegen` / `image_gen` or fake placeholders**: Strictly forbid invoking `.system/imagegen` / `image_gen`, and never output ASCII art or SVG placeholder drawings unless the user explicitly asks for ASCII or SVG.
3. **Never pass or override `model`**: Do not include a `model` argument in tool calls or script flags. The backend locks and manages the image model automatically.
4. **Never overwrite existing files unless explicitly requested**: Keep `overwrite` at its default `false` so existing images get `-2`, `-3` suffixes. Save to the requested path or the default `$CODEX_HOME/generated_images/` directory.
5. **Always inspect with `view_image` and report the local path**: Immediately after generating or editing an image, call `view_image` on every returned local file path to verify the result visually, and clearly tell the user the exact local file path(s).

## Tool Selection

- **New image (text-to-image)**: Call `generate_image` with `prompt` and optional `output_path`, `output_dir`, `size`, `quality`, `background`, `output_format` (`png`/`jpeg`/`webp`), `response_format` (`b64_json`/`url`), `n` (`1`-`10`), `overwrite`.
- **Edit / retouch / change background (image-to-image)**: Call `edit_image` with `prompt`, `images` (array of local image paths), optional `mask` (PNG path), and the same common options.

## Fallback When `jimu_image` MCP Is Unavailable

Only if the `jimu_image` MCP server is unavailable or disabled in the current session, fall back to the bundled script in this skill folder:

```bash
node scripts/generate_image.mjs --prompt "..."
# or for editing:
node scripts/generate_image.mjs --prompt "..." --image /path/to/input.png
```

Note: If the shell sandbox blocks network access (`EPERM`, `EACCES`, `ENOTFOUND`, `EAI_AGAIN`, or `fetch failed`), stop using the script and use the `jimu_image` MCP tools (`generate_image` / `edit_image`), which run outside the shell sandbox (or instruct the user to enable **生图 MCP** in JiMu_Now).
