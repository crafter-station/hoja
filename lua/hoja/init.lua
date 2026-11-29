local M = {}

local SHELL = "com.superlogical.terminal.shell"
local TERMINAL = "com.superlogical.terminal"

local JSON_NULL = {}

local function file_path(url)
  if type(url) ~= "string" then return nil end
  local path = url:match("^file://[^/]*(/.*)$")
  if path == nil then return nil end
  return (path:gsub("%%(%x%x)", function(hex)
    return string.char(tonumber(hex, 16))
  end))
end

local function json_decode(text)
  if type(text) ~= "string" then return nil end
  local pos = 1
  local escapes = {
    ['"'] = '"', ["\\"] = "\\", ["/"] = "/",
    b = "\b", f = "\f", n = "\n", r = "\r", t = "\t",
  }

  local function skip()
    local _, stop = text:find("^[ \t\r\n]*", pos)
    pos = (stop or (pos - 1)) + 1
  end

  local function parse_string()
    pos = pos + 1
    local out = {}
    while pos <= #text do
      local c = text:sub(pos, pos)
      if c == '"' then
        pos = pos + 1
        return table.concat(out)
      elseif c == "\\" then
        local esc = text:sub(pos + 1, pos + 1)
        if esc == "u" then
          local code = tonumber(text:sub(pos + 2, pos + 5), 16)
          pos = pos + 6
          if code == nil then return nil end
          if code < 0x80 then
            out[#out + 1] = string.char(code)
          else
            out[#out + 1] = "?"
          end
        else
          local mapped = escapes[esc]
          if mapped == nil then return nil end
          out[#out + 1] = mapped
          pos = pos + 2
        end
      else
        out[#out + 1] = c
        pos = pos + 1
      end
    end
    return nil
  end

  local parse_value

  local function parse_array()
    pos = pos + 1
    local out = {}
    skip()
    if text:sub(pos, pos) == "]" then
      pos = pos + 1
      return out
    end
    while true do
      local value = parse_value()
      if value == nil then return nil end
      out[#out + 1] = value
      skip()
      local c = text:sub(pos, pos)
      if c == "," then
        pos = pos + 1
      elseif c == "]" then
        pos = pos + 1
        return out
      else
        return nil
      end
    end
  end

  local function parse_object()
    pos = pos + 1
    local out = {}
    skip()
    if text:sub(pos, pos) == "}" then
      pos = pos + 1
      return out
    end
    while true do
      skip()
      if text:sub(pos, pos) ~= '"' then return nil end
      local key = parse_string()
      if key == nil then return nil end
      skip()
      if text:sub(pos, pos) ~= ":" then return nil end
      pos = pos + 1
      local value = parse_value()
      if value == nil then return nil end
      out[key] = value
      skip()
      local c = text:sub(pos, pos)
      if c == "," then
        pos = pos + 1
      elseif c == "}" then
        pos = pos + 1
        return out
      else
        return nil
      end
    end
  end

  local function parse_number()
    local number = text:match("^-?%d+%.?%d*[eE]?[-+]?%d*", pos)
    if number == nil then return nil end
    pos = pos + #number
    return tonumber(number)
  end

  parse_value = function()
    skip()
    local c = text:sub(pos, pos)
    if c == "" then return nil end
    if c == "{" then return parse_object() end
    if c == "[" then return parse_array() end
    if c == '"' then return parse_string() end
    if text:sub(pos, pos + 3) == "true" then
      pos = pos + 4
      return true
    end
    if text:sub(pos, pos + 4) == "false" then
      pos = pos + 5
      return false
    end
    if text:sub(pos, pos + 3) == "null" then
      pos = pos + 4
      return JSON_NULL
    end
    if c == "-" or c:match("%d") ~= nil then return parse_number() end
    return nil
  end

  local ok, decoded = pcall(parse_value)
  if not ok then return nil end
  return decoded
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

local function ctl_opts(dir, timeout)
  local opts = { timeout = timeout or 3 }
  if dir ~= nil and dir ~= "" then opts.cwd = dir end
  return opts
end

local function anchor_env(ctx)
  if ctx == nil or ctx.block_id == nil then return nil end
  return { HOJA_ANCHOR = tostring(ctx.block_id) }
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

  local function open_split(ctx, label, command, dir, env)
    local options = { command = command }
    if dir ~= nil and dir ~= "" then options.cwd = dir end
    if env ~= nil and next(env) ~= nil then options.env = env end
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

  local function with_block(args, block)
    if block ~= nil then
      args[#args + 1] = "--block"
      args[#args + 1] = tostring(block)
    end
    return args
  end

  local function no_reader_error(res)
    if res == nil then return true end
    local payload = json_decode(res.stdout or "")
    if type(payload) == "table" and type(payload.error) == "string" then
      if payload.error == "no_live_reader" or payload.error == "no_match" then
        return true
      end
    end
    local blob = tostring(res.stderr or "") .. "\n" .. tostring(res.stdout or "")
    local lower = blob:lower()
    return blob:find("no_live_reader", 1, true) ~= nil
      or lower:find("no live hoja reader", 1, true) ~= nil
      or lower:find("could not reach the reader", 1, true) ~= nil
  end

  local function forward_to_live(ctx, target, dir)
    if target == nil or target == "" then return false end
    local args = argv("ctl", "open", "--focus", "--json")
    if ctx ~= nil and ctx.block_id ~= nil then with_block(args, ctx.block_id) end
    args[#args + 1] = "--"
    args[#args + 1] = target
    local res = rex.exec(args, ctl_opts(dir))
    if res ~= nil and res.ok then return true end
    if no_reader_error(res) then return false end
    local payload = json_decode((res or {}).stdout or "")
    local message = nil
    if type(payload) == "table" and type(payload.message) == "string" then
      message = payload.message
    end
    error("hoja: " .. (message or ("couldn't open " .. tostring(target))), 0)
  end

  local function read_status(dir, block)
    local args = argv("ctl", "status", "--json")
    if block ~= nil then with_block(args, block) end
    local res = rex.exec(args, ctl_opts(dir))
    if res == nil or not res.ok then return nil end
    local decoded = json_decode(res.stdout or "")
    if type(decoded) ~= "table" then return nil end
    return decoded
  end

  local function status_docs(status)
    if type(status) ~= "table" then return nil end
    local docs = status.docs
    if type(docs) ~= "table" and type(status.data) == "table" then
      docs = status.data.docs
    end
    if type(docs) ~= "table" then return nil end
    return docs
  end

  local function doc_id(doc)
    if type(doc) ~= "table" then return nil end
    for _, key in ipairs({ "state_key", "doc_key", "key", "id" }) do
      local value = doc[key]
      if type(value) == "string" and value ~= "" then return value end
    end
    local index = doc.index
    if type(index) == "number" then return tostring(index) end
    if type(index) == "string" and index ~= "" then return index end
    return nil
  end

  rex.action{
    name = "hoja_open",
    title = "Hoja: Open PDF / Paper / File",
    description = "Open any PDF, remote https://...pdf URL, arXiv ID, .tex, or .md with LaTeX, reusing the live reader when one is anchored to this pane.",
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
      if forward_to_live(ctx, target, dir) then return end
      open_split(ctx, "hoja", argv("--", target), dir, anchor_env(ctx))
    end,
  }

  rex.action{
    name = "hoja_open_split",
    title = "Hoja: Open Side-by-Side (New Split)",
    description = "Open a document in a brand new split beside this pane, for reading two papers at the same time.",
    category = "Hoja",
    keywords = "hoja open split side by side new pane parallel second paper",
    args = { target = "string?" },
    run = function(ctx, args)
      local dir = pane_cwd(ctx)
      local target = args and args.target
      if target == nil or target == "" then
        if not can_pick() then
          error("hoja: palette picker requires Rex 17+. Run `hoja document.pdf` in a pane.", 0)
        end
        local answer = rex.ui.pick{
          title = "Hoja: Open Side-by-Side (New Split)",
          placeholder = "Pick a PDF, paste an https://...pdf URL, or type an arXiv ID (e.g. 1706.03762), .tex, or .md path",
          items = list_candidates(dir, { ".pdf", ".md", ".tex" }),
          allow_other = true,
        }
        target = extract_target(answer, dir)
        if target == nil then return end
      end
      open_split(ctx, "hoja", argv("--", target), dir, anchor_env(ctx))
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
      open_split(ctx, "hoja watch", argv("--watch", "--", target), dir, anchor_env(ctx))
    end,
  }

  rex.action{
    name = "hoja_arxiv",
    title = "Hoja: Open arXiv Paper or PDF URL",
    description = "Open an arXiv paper by ID or URL, or any remote https://...pdf URL, reusing the live reader when one is anchored to this pane.",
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
      if forward_to_live(ctx, id, dir) then return end
      open_split(ctx, "hoja", argv("--", id), dir, anchor_env(ctx))
    end,
  }

  rex.action{
    name = "hoja_switch",
    title = "Hoja: Switch Document",
    description = "Switch the live reader to another document already open in its stack.",
    category = "Hoja",
    keywords = "hoja switch buffer stack paper doc",
    run = function(ctx)
      local dir = pane_cwd(ctx)
      local block = nil
      if ctx ~= nil and ctx.block_id ~= nil then block = ctx.block_id end
      local status = read_status(dir, block)
      local docs = status_docs(status)
      if type(docs) ~= "table" or #docs == 0 then
        error("hoja: no open documents. Open a paper first with Hoja: Open PDF / Paper / File.", 0)
      end
      if not can_pick() then
        error("hoja: palette picker requires Rex 17+. Run `hoja ctl switch -- <id>` in a pane.", 0)
      end
      local active_key = type(status) == "table" and status.state_key or nil
      local items = {}
      for _, doc in ipairs(docs) do
        local id = type(doc) == "table" and doc_id(doc) or nil
        if id ~= nil then
          local page = 1
          local total = 1
          local title = nil
          local marks = 0
          local unseen = nil
          if type(doc) == "table" then
            page = tonumber(doc.page_1) or page
            total = tonumber(doc.total_pages) or total
            title = doc.title or doc.display_title
            marks = tonumber(doc.annot_count) or tonumber(doc.notes) or 0
            if type(doc.unseen) == "string" and doc.unseen ~= "" then
              unseen = doc.unseen
            end
          end
          local subtitle = tostring(page) .. "/" .. tostring(total)
          if unseen ~= nil then
            subtitle = subtitle .. "  unseen by " .. unseen
          end
          if marks > 0 then
            subtitle = subtitle .. "  " .. tostring(marks) .. " marks"
          end
          if type(active_key) == "string" and type(doc) == "table" and doc.state_key == active_key then
            subtitle = subtitle .. "  (active)"
          end
          items[#items + 1] = {
            id = id,
            title = type(title) == "string" and title or id,
            subtitle = subtitle,
          }
        end
      end
      if #items == 0 then
        error("hoja: the reader reported no documents. Check `hoja ctl status`.", 0)
      end
      local answer = rex.ui.pick{
        title = "Hoja: Switch Document",
        placeholder = "Pick the document to show in the reader",
        items = items,
      }
      local chosen = nil
      if type(answer) == "table" then
        chosen = answer.id or answer.text
      elseif type(answer) == "string" then
        chosen = answer
      end
      if chosen == nil then return end
      chosen = tostring(chosen):match("^%s*(.-)%s*$")
      if chosen == "" then return end
      local args = argv("ctl", "switch")
      if block ~= nil then with_block(args, block) end
      args[#args + 1] = "--"
      args[#args + 1] = chosen
      local res = rex.exec(args, ctl_opts(dir))
      if res == nil or not res.ok then
        error("hoja: couldn't switch to " .. chosen .. ". Check `hoja ctl status`.", 0)
      end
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
