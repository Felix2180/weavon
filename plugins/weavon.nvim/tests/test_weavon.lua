-- Tests of weavon.nvim with a small stand-in for the Neovim API. They check the
-- argument lists that the commands give to weavon and the diagnostic items.
--
--   luajit plugins/weavon.nvim/tests/test_weavon.lua   (from the repository root)
local root = arg[0]:match("^(.*)/tests/[^/]+$") or "."
package.path = root .. "/lua/?.lua;" .. root .. "/lua/?/init.lua;" .. package.path

local buffer = { name = "/docs/notes.md", filetype = "markdown", modified = false, lines = { "# A", "", "text" } }

local function list_extend(dst, src)
  for _, value in ipairs(src) do
    table.insert(dst, value)
  end
  return dst
end

_G.vim = {
  log = { levels = { INFO = 2, WARN = 3, ERROR = 4 } },
  diagnostic = { severity = { ERROR = 1, WARN = 2, INFO = 3, HINT = 4 } },
  api = {
    nvim_create_namespace = function() return 1 end,
    nvim_create_augroup = function() return 1 end,
    nvim_buf_get_name = function() return buffer.name end,
    nvim_buf_get_lines = function() return buffer.lines end,
    nvim_get_current_buf = function() return 7 end,
  },
  bo = setmetatable({}, { __index = function() return buffer end }),
  fs = { dirname = function(path) return (path:match("^(.*)/[^/]*$")) end },
  fn = {
    getcwd = function() return "/work" end,
    fnamemodify = function(path, modifier)
      if modifier == ":r" then return (path:gsub("%.[^./]*$", "")) end
      if modifier == ":p" then return path:sub(1, 1) == "/" and path or "/work/" .. path end
      return path
    end,
  },
  list_extend = list_extend,
  notify = function(message) _G.last_notice = message end,
}

local weavon = require("weavon")
local calls = {}
weavon.run = function(args, opts) table.insert(calls, { args = args, opts = opts }) end

local failures = 0
local function check(name, ok)
  print((ok and "ok " or "not ok ") .. name)
  if not ok then failures = failures + 1 end
end
local function same(a, b)
  if #a ~= #b then return false end
  for i = 1, #a do
    if a[i] ~= b[i] then return false end
  end
  return true
end

local items = weavon.to_diagnostics({
  { code = "W001", severity = "warning", message = "skip", help = "use H2",
    location = { start_line = 3, start_col = 5, end_line = 3, end_col = 6 } },
  { code = "E1", severity = "error", message = "bad", location = { start_line = 1, start_col = 1 } },
})
check("to_diagnostics makes 0-based positions", items[1].lnum == 2 and items[1].col == 4 and items[1].end_col == 5)
check("to_diagnostics keeps the code and the help", items[1].code == "W001" and items[1].message == "skip\nuse H2")
check("to_diagnostics maps the severity", items[1].severity == 2 and items[2].severity == 1)

check("output_path puts the output next to the source", weavon.output_path("/docs/notes.md", "html") == "/docs/notes.html")
check("output_path never returns the source file", weavon.output_path("/docs/notes.md", "md") == "/docs/notes.out.md")

weavon.convert("pdf")
check("convert reads a saved buffer by path", same(calls[1].args,
  { "/docs/notes.md", "-t", "pdf", "-o", "/docs/notes.pdf", "--pdf-engine=embedded" }))
check("convert runs in the folder of the file", calls[1].opts.cwd == "/docs")

buffer.modified = true
weavon.convert("html")
check("convert sends a modified buffer on standard input", same(calls[2].args,
  { "-f", "markdown", "-", "-t", "html", "-o", "/docs/notes.html", "-s" }) and calls[2].opts.stdin == "# A\n\ntext\n")

weavon.diff("old.md")
check("diff gives the format of the unsaved text with --from-new", same(calls[3].args,
  { "diff", "/work/old.md", "--from-new", "markdown", "-", "-t", "html", "-o", "/docs/notes.diff.html", "-s" }))

weavon.convert("nope")
check("convert refuses an unknown format", #calls == 3 and _G.last_notice:find("nope", 1, true) ~= nil)

if failures > 0 then
  os.exit(1)
end
