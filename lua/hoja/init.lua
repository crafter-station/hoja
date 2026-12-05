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
  if type(rex) == "table" and type(rex.json) == "table" and type(rex.json.decode) == "function" then
    local ok, native = pcall(rex.json.decode, text)
    if ok and native ~= nil then return native end
  end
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

  local function pane_size(ctx)
    if ctx == nil or ctx.block_id == nil then return nil end
    local cur = rex.block.call(TERMINAL, "size", { block_id = ctx.block_id })
    if type(cur) ~= "table" or type(cur.columns) ~= "number" or type(cur.rows) ~= "number" then
      return nil
    end
    if cur.columns <= 0 or cur.rows <= 0 then return nil end
    return cur
  end

  local function presize_block(cur, created, w_frac, h_frac)
    if cur == nil then return end
    if type(created) ~= "table" or type(created.block_ids) ~= "table" then return end
    local new_id = created.block_ids[1]
    if type(new_id) ~= "string" or new_id == "" then return end
    local req = {
      block_id = new_id,
      columns = math.max(20, math.floor(cur.columns * (w_frac or 0.5))),
      rows = math.max(10, math.floor(cur.rows * (h_frac or 1.0))),
    }
    if type(cur.cell_width_px) == "number" and cur.cell_width_px > 0
      and type(cur.cell_height_px) == "number" and cur.cell_height_px > 0 then
      req.cell_width_px = cur.cell_width_px
      req.cell_height_px = cur.cell_height_px
    end
    pcall(rex.block.call, TERMINAL, "resize", req)
  end

  local function open_split(ctx, label, command, dir, env)
    local cur = pane_size(ctx)
    local options = { command = command, exit = { on_completion = true } }
    if type(command) == "table" and type(command[1]) == "string" and command[1]:sub(1, 1) == "/" then
      options.shell = "none"
    end
    if dir ~= nil and dir ~= "" then options.cwd = dir end
    if env ~= nil and next(env) ~= nil then options.env = env end
    local layout = { block = { flavor = SHELL, label = label, options = options } }
    if ctx.block_id == nil then
      local _, err = rex.session.new_window{ label = label, layout = layout, focus = true }
      if err ~= nil then error("hoja: couldn't open a tab: " .. tostring(err), 0) end
      return
    end
    local created, err = rex.session.new_split{
      anchor_id = ctx.block_id,
      direction = "horizontal",
      side = "after",
      focus = true,
      layout = layout,
    }
    if err ~= nil then error("hoja: couldn't open a split: " .. tostring(err), 0) end
    presize_block(cur, created, 0.5, 1.0)
  end

  local function open_float(ctx, label, command, dir, env, bounds)
    local cur = pane_size(ctx)
    local options = { command = command, exit = { on_completion = true } }
    if type(command) == "table" and type(command[1]) == "string" and command[1]:sub(1, 1) == "/" then
      options.shell = "none"
    end
    if dir ~= nil and dir ~= "" then options.cwd = dir end
    if env ~= nil and next(env) ~= nil then options.env = env end
    local layout = { block = { flavor = SHELL, label = label, options = options } }
    local rect = bounds or opts.diagram_bounds or { 0.06, 0.05, 0.88, 0.90 }
    if type(rex.session) == "table" and type(rex.session.new_layer) == "function" then
      local created, err = rex.session.new_layer{
        bounds = rect,
        focus = true,
        layout = layout,
      }
      if err == nil then
        local wf = type(rect) == "table" and (rect[3] or rect.w) or 0.88
        local hf = type(rect) == "table" and (rect[4] or rect.h) or 0.90
        presize_block(cur, created, wf, hf)
        return
      end
    end
    open_split(ctx, label, command, dir, env)
  end

  local function capture_pane_tail(ctx, max_bytes)
    if ctx == nil or ctx.block_id == nil then return nil end
    local limit = max_bytes or 262144
    local res = rex.block.call(TERMINAL, "format", {
      block_id = ctx.block_id,
      format = "text",
      unwrap = true,
      trim = true,
      max_bytes = limit,
    })
    if type(res) ~= "table" then return nil end
    local content = res.content
    if type(content) ~= "string" then return nil end
    if res.id == nil or res.eof == true or type(res.total) ~= "number" or res.total <= #content then
      return content
    end
    local offset = math.max(0, res.total - limit)
    local chunks = {}
    for _ = 1, 8 do
      local chunk = rex.block.call(TERMINAL, "blob_read", {
        block_id = ctx.block_id,
        id = res.id,
        offset = offset,
        max_bytes = limit,
      })
      if type(chunk) ~= "table" or type(chunk.data) ~= "string" then break end
      chunks[#chunks + 1] = chunk.data
      offset = offset + #chunk.data
      if chunk.eof == true or #chunk.data == 0 then break end
    end
    if #chunks > 0 then
      return table.concat(chunks)
    end
    return content
  end

  local function scan_diagrams_from_text(dir, text)
    if type(text) ~= "string" or text == "" then return {} end
    local opts_exec = { timeout = 5, stdin = text }
    if dir ~= nil and dir ~= "" then opts_exec.cwd = dir end
    local res = rex.exec(argv("diagram", "scan", "--json"), opts_exec)
    if res == nil or not res.ok then return {} end
    local decoded = json_decode(res.stdout or "")
    if type(decoded) ~= "table" or type(decoded.diagrams) ~= "table" then return {} end
    return decoded.diagrams
  end

  local function scan_diagrams_from_clipboard(dir)
    local opts_exec = { timeout = 3 }
    if dir ~= nil and dir ~= "" then opts_exec.cwd = dir end
    local res = rex.exec(argv("diagram", "scan", "--clipboard", "--json"), opts_exec)
    if res == nil or not res.ok then return {} end
    local decoded = json_decode(res.stdout or "")
    if type(decoded) ~= "table" or type(decoded.diagrams) ~= "table" then return {} end
    return decoded.diagrams
  end

  local function stage_diagram(dir, item)
    local args = argv("diagram", "stage", "--kind", tostring(item.kind or "mermaid"), "--json")
    if type(item.title) == "string" and item.title ~= "" then
      args[#args + 1] = "--title"
      args[#args + 1] = item.title
    end
    local opts_exec = { timeout = 5, stdin = tostring(item.source or "") }
    if dir ~= nil and dir ~= "" then opts_exec.cwd = dir end
    local res = rex.exec(args, opts_exec)
    if res == nil or not res.ok then
      local detail = (res and res.stderr or ""):match("^%s*(.-)%s*$")
      error("hoja: couldn't stage diagram" .. (detail ~= "" and (": " .. detail) or ""), 0)
    end
    local decoded = json_decode(res.stdout or "")
    if type(decoded) ~= "table" or type(decoded.path) ~= "string" or decoded.path == "" then
      error("hoja: diagram stage returned no path", 0)
    end
    return decoded.path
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
          placeholder = "Pick a PDF, .md, .tex, .typ, .mmd, .dot, URL, or arXiv ID (e.g. 1706.03762)",
          items = list_candidates(dir, { ".pdf", ".md", ".tex", ".typ", ".mmd", ".mermaid", ".dot", ".gv" }),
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
          placeholder = "Pick a PDF, .md, .tex, .typ, .mmd, .dot, URL, or arXiv ID (e.g. 1706.03762)",
          items = list_candidates(dir, { ".pdf", ".md", ".tex", ".typ", ".mmd", ".mermaid", ".dot", ".gv" }),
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
          placeholder = "Pick a .md, .tex, .typ, .mmd, .dot, or .pdf to live-preview",
          items = list_candidates(dir, { ".md", ".tex", ".typ", ".mmd", ".mermaid", ".dot", ".gv", ".pdf" }),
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

  local function preview_diagram(ctx, layout_mode, source_mode)
    local dir = pane_cwd(ctx)
    local mode = layout_mode or opts.diagram_layout or "float"
    local src = source_mode or "auto"

    local candidates = {}
    local seen_hashes = {}

    local function append_items(list, origin_prefix)
      if type(list) ~= "table" then return end
      for _, item in ipairs(list) do
        if type(item) == "table" and type(item.source) == "string" and item.source ~= "" then
          local key = tostring(item.hash or (#candidates + 1))
          if not seen_hashes[key] then
            seen_hashes[key] = true
            local sub = tostring(item.subtitle or item.kind or "diagram")
            if origin_prefix ~= nil and origin_prefix ~= "" then
              sub = origin_prefix .. " · " .. sub
            end
            candidates[#candidates + 1] = {
              id = tostring(#candidates + 1),
              title = tostring(item.title or item.diagram_type or "diagram"),
              subtitle = sub,
              kind = tostring(item.kind or "mermaid"),
              diagram_type = tostring(item.diagram_type or "diagram"),
              source = item.source,
            }
          end
        end
      end
    end

    if src == "clipboard" then
      append_items(scan_diagrams_from_clipboard(dir), "clipboard")
    elseif src == "pane" then
      append_items(scan_diagrams_from_text(dir, capture_pane_tail(ctx)), nil)
    else
      local pane_items = scan_diagrams_from_text(dir, capture_pane_tail(ctx))
      append_items(pane_items, nil)
      if #candidates == 0 then
        append_items(scan_diagrams_from_clipboard(dir), "clipboard")
      elseif #candidates > 1 then
        append_items(scan_diagrams_from_clipboard(dir), "clipboard")
      end
    end

    if #candidates == 0 then
      if src == "clipboard" then
        error("hoja: no Mermaid or Graphviz diagram found in the clipboard.", 0)
      elseif src == "pane" then
        error("hoja: no Mermaid or Graphviz diagram found in this pane.", 0)
      else
        error("hoja: no Mermaid or Graphviz diagram found in this pane or clipboard.", 0)
      end
    end

    local chosen = candidates[1]
    if #candidates > 1 and can_pick() then
      local pick_items = {}
      for _, item in ipairs(candidates) do
        pick_items[#pick_items + 1] = {
          id = item.id,
          title = item.title,
          subtitle = item.subtitle,
        }
      end
      local answer = rex.ui.pick{
        title = mode == "split" and "Hoja: Open Diagram in Split" or "Hoja: Preview Diagram",
        placeholder = "Newest diagram first. Press Return to open.",
        items = pick_items,
      }
      local picked_id = nil
      if type(answer) == "table" then
        picked_id = answer.id or answer.text
      elseif type(answer) == "string" then
        picked_id = answer
      end
      if picked_id == nil then return end
      local idx = tonumber(picked_id)
      if idx == nil or candidates[idx] == nil then return end
      chosen = candidates[idx]
    end

    local staged_path = stage_diagram(dir, chosen)
    local label = chosen.diagram_type ~= "" and chosen.diagram_type or "hoja diagram"
    if mode == "split" then
      if forward_to_live(ctx, staged_path, dir) then return end
      open_split(ctx, label, argv("--", staged_path), dir, anchor_env(ctx))
    else
      open_float(ctx, label, argv("--", staged_path), dir, anchor_env(ctx))
    end
  end

  rex.action{
    name = "hoja_diagram",
    title = "Hoja: Preview Diagram",
    description = "Scan this pane (or clipboard fallback) for Mermaid or Graphviz diagrams and open a Quick Look floating preview.",
    category = "Hoja",
    keywords = "hoja diagram mermaid sequence flowchart graphviz dot peek float preview pane",
    args = { layout = "string?", source = "string?" },
    run = function(ctx, args)
      preview_diagram(ctx, args and args.layout, args and args.source)
    end,
  }

  rex.action{
    name = "hoja_diagram_split",
    title = "Hoja: Open Diagram in Split",
    description = "Scan this pane (or clipboard fallback) for Mermaid or Graphviz diagrams and open in the anchored hoja side split.",
    category = "Hoja",
    keywords = "hoja diagram mermaid sequence flowchart graphviz dot split stack annotate",
    args = { source = "string?" },
    run = function(ctx, args)
      preview_diagram(ctx, "split", args and args.source)
    end,
  }

  rex.action{
    name = "hoja_diagram_clipboard",
    title = "Hoja: Preview Diagram from Clipboard",
    description = "Render a Mermaid or Graphviz diagram from the clipboard in a Quick Look floating preview.",
    category = "Hoja",
    keywords = "hoja diagram clipboard paste mermaid sequence flowchart graphviz dot",
    args = { layout = "string?" },
    run = function(ctx, args)
      preview_diagram(ctx, args and args.layout, "clipboard")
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

  if type(opts.keys) == "table" then
    if opts.keys.diagram then rex.bind(opts.keys.diagram, "hoja_diagram") end
    if opts.keys.diagram_split then rex.bind(opts.keys.diagram_split, "hoja_diagram_split") end
    if opts.keys.diagram_clipboard then rex.bind(opts.keys.diagram_clipboard, "hoja_diagram_clipboard") end
    if opts.keys.open then rex.bind(opts.keys.open, "hoja_open") end
    if opts.keys.watch then rex.bind(opts.keys.watch, "hoja_watch") end
  end
end

return M
