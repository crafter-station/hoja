local M = {}

local SHELL = "com.superlogical.terminal.shell"
local TERMINAL = "com.superlogical.terminal"

local function file_path(url)
  if type(url) ~= "string" then return nil end
  local path = url:match("^file://[^/]*(/.*)$")
  if path == nil then return nil end
  return (path:gsub("%%(%x%x)", function(hex)
    return string.char(tonumber(hex, 16))
  end))
end

local function pane_cwd(ctx)
  if ctx.block_id == nil then return nil end
  local info = rex.block.call(TERMINAL, "process", { block_id = ctx.block_id })
  if type(info) == "table" and type(info.foreground) == "table"
    and type(info.foreground.cwd) == "string" and info.foreground.cwd ~= "" then
    return info.foreground.cwd
  end
  local pwd = rex.block.call(TERMINAL, "pwd", { block_id = ctx.block_id })
  if type(pwd) ~= "table" then return nil end
  return file_path(pwd.pwd)
end

local function can_pick()
  return type(rex.ui) == "table" and type(rex.ui.pick) == "function"
end

local function list_candidates(dir, extensions)
  local items = {}
  local seen = {}

  local function add_dir(folder, tag, prefix_path)
    if folder == nil or folder == "" then return end
    local res = rex.exec({ "ls", "-1", folder }, { timeout = 3 })
    if res == nil or not res.ok then return end
    for name in (res.stdout or ""):gmatch("[^\r\n]+") do
      local lower = name:lower()
      for _, ext in ipairs(extensions) do
        if lower:sub(-#ext) == ext then
          local full = prefix_path and (folder .. "/" .. name) or name:gsub("%.pdf$", "")
          if not seen[full] then
            seen[full] = true
            items[#items + 1] = {
              id = full,
              title = name,
              subtitle = tag,
            }
          end
          break
        end
      end
    end
  end

  add_dir(dir, dir or "", true)

  local home = os.getenv("HOME") or ""
  if home ~= "" then
    add_dir(home .. "/Library/Caches/hoja/arxiv", "cached arXiv", false)
    add_dir(home .. "/.cache/hoja/arxiv", "cached arXiv", false)
  end

  return items
end

local function expand_home(text)
  if text == "~" then
    local home = os.getenv("HOME")
    if home == nil or home == "" then return text end
    return home
  end
  if text:sub(1, 2) == "~/" then
    local home = os.getenv("HOME")
    if home == nil or home == "" then return text end
    return home .. text:sub(2)
  end
  return text
end

local function extract_target(answer, dir)
  if answer == nil then return nil end
  if type(answer) == "table" then
    local text = (answer.text or ""):match("^%s*(.-)%s*$")
    if text == "" then return nil end
    if text:match("^[Hh][Tt][Tt][Pp][Ss]?://") or text:match("^arxiv:") or text:match("^%d%d%d%d%.%d%d%d%d") then
      return text
    end
    text = expand_home(text)
    local first = text:sub(1, 1)
    if first == "/" or dir == nil then
      return text
    end
    return dir .. "/" .. text
  end
  if type(answer) == "string" and answer ~= "" then
    return expand_home(answer)
  end
  return nil
end

function M.setup(opts)
  opts = opts or {}
  local bin = opts.bin or { "hoja" }
  if type(bin) == "string" then bin = { bin } end

  local function argv(...)
    local out = {}
    for _, part in ipairs(bin) do out[#out + 1] = part end
    for _, part in ipairs({ ... }) do out[#out + 1] = part end
    return out
  end

  local function open_split(ctx, label, command, dir)
    local options = { command = command }
    if dir ~= nil and dir ~= "" then options.cwd = dir end
    local layout = { block = { flavor = SHELL, label = label, options = options } }
    if ctx.block_id == nil then
      local _, err = rex.session.new_window{ label = label, layout = layout, focus = true }
      if err ~= nil then error("hoja: couldn't open a tab: " .. tostring(err), 0) end
      return
    end
    local _, err = rex.session.new_split{
      anchor_id = ctx.block_id,
      direction = "horizontal",
      side = "after",
      focus = true,
      layout = layout,
    }
    if err ~= nil then error("hoja: couldn't open a split: " .. tostring(err), 0) end
  end

  rex.action{
    name = "hoja_open",
    title = "Hoja: Open PDF / Paper / File",
    description = "Open any PDF, remote https://...pdf URL, arXiv ID, .tex, or .md with LaTeX in a split pane beside this one.",
    category = "Hoja",
    keywords = "hoja paper pdf url arxiv latex markdown read document",
    args = { target = "string?" },
    run = function(ctx, args)
      local dir = pane_cwd(ctx)
      local target = args and args.target
      if target == nil or target == "" then
        if not can_pick() then
          error("hoja: palette picker requires Rex 17+. Run `hoja document.pdf` in a pane.", 0)
        end
        local answer = rex.ui.pick{
          title = "Hoja: Open PDF / Paper / File",
          placeholder = "Pick a PDF, paste an https://...pdf URL, or type an arXiv ID (e.g. 1706.03762), .tex, or .md path",
          items = list_candidates(dir, { ".pdf", ".md", ".tex" }),
          allow_other = true,
        }
        target = extract_target(answer, dir)
        if target == nil then return end
      end
      open_split(ctx, "hoja", argv("--", target), dir)
    end,
  }

  rex.action{
    name = "hoja_watch",
    title = "Hoja: Watch File (Live LaTeX / Markdown)",
    description = "Open a .md, .tex, or .pdf with --watch in a split pane for live reload on save.",
    category = "Hoja",
    keywords = "hoja watch live latex tex markdown preview",
    args = { target = "string?" },
    run = function(ctx, args)
      local dir = pane_cwd(ctx)
      local target = args and args.target
      if target == nil or target == "" then
        if not can_pick() then
          error("hoja: palette picker requires Rex 17+. Run `hoja <file> --watch` in a pane.", 0)
        end
        local answer = rex.ui.pick{
          title = "Hoja: Watch File",
          placeholder = "Pick a .md, .tex, or .pdf to live-preview",
          items = list_candidates(dir, { ".md", ".tex", ".pdf" }),
          allow_other = true,
        }
        target = extract_target(answer, dir)
        if target == nil then return end
      end
      open_split(ctx, "hoja watch", argv("--watch", "--", target), dir)
    end,
  }

  rex.action{
    name = "hoja_arxiv",
    title = "Hoja: Open arXiv Paper or PDF URL",
    description = "Open an arXiv paper by ID or URL, or any remote https://...pdf URL, in a split pane.",
    category = "Hoja",
    keywords = "hoja arxiv paper pdf url research remote",
    args = { id = "string?" },
    run = function(ctx, args)
      local dir = pane_cwd(ctx)
      local id = args and args.id
      if id == nil or id == "" then
        if not can_pick() then
          error("hoja: palette picker requires Rex 17+. Run `hoja 1706.03762` in a pane.", 0)
        end
        local answer = rex.ui.pick{
          title = "Hoja: Open arXiv Paper or PDF URL",
          placeholder = "Enter arXiv ID (e.g. 1706.03762) or https://...pdf URL",
          items = list_candidates(nil, { ".pdf" }),
          allow_other = true,
        }
        id = extract_target(answer, dir)
        if id == nil then return end
      end
      open_split(ctx, "hoja", argv("--", id), dir)
    end,
  }

  rex.action{
    name = "hoja_doctor",
    title = "Hoja: Doctor",
    description = "Check Kitty graphics, OSC theme, libpdfium, tectonic, and typst in Rex.",
    category = "Hoja",
    keywords = "hoja doctor diagnostics theme graphics",
    run = function(ctx)
      local dir = pane_cwd(ctx)
      local cmd = { "sh", "-c", "\"$@\" doctor; echo; printf 'Press enter to close.'; read -r _", "_" }
      for _, part in ipairs(bin) do cmd[#cmd + 1] = part end
      open_split(ctx, "hoja doctor", cmd, dir)
    end,
  }
end

return M
