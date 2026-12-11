
local type, error, select, tostring, tonumber, setmetatable, getmetatable =
  type, error, select, tostring, tonumber, setmetatable, getmetatable
local pcall, load, ipairs, next, rawget, rawset = pcall, load, ipairs, next, rawget, rawset
local sub, find, format, rep = string.sub, string.find, string.format, string.rep
local byte = string.byte
local concat, unpack, pack = table.concat, table.unpack, table.pack
local mathtype, floor, tointeger = math.type, math.floor, math.tointeger

local active = nil
local function op(name, ...)
  if active == nil then
    error('the sandbox has no file system outside a conversion', 3)
  end
  return active(name, ...)
end

local function not_available(name)
  return function() error(name .. ' is not available in sandboxed mode', 2) end
end

local function argcheck(cond, n, fname, msg)
  if not cond then error(format("bad argument #%d to '%s' (%s)", n, fname, msg), 3) end
end

local function checkstring(value, n, fname)
  local kind = type(value)
  if kind == 'number' then return tostring(value) end
  argcheck(kind == 'string', n, fname,
    'string expected, got ' .. (value == nil and 'no value' or kind))
  return value
end

-- Files ------------------------------------------------------------------

local FILE = {}
-- `__metatable` hides the metatable from `getmetatable`, so a script
-- cannot change `__gc` or `__index` of the files.
local FILE_MT = { __index = FILE, __name = 'FILE*', __metatable = 'weavon.vfs.file' }
-- Each file of the sandbox. `getmetatable` cannot identify a file, because
-- the metatable is hidden.
local files = setmetatable({}, { __mode = 'k' })
-- Immutable open-time paths for sandboxed files so scripts cannot tamper
-- with `file.path` to redirect flush or `__gc` writes.
local file_paths = setmetatable({}, { __mode = 'k' })
-- The open files that hold bytes to write, so that the end of a conversion
-- can flush them.
local open_files = setmetatable({}, { __mode = 'k' })
-- The files that the garbage collector found while the host was busy: the
-- end of the conversion writes them.
local pending = {}

local function new_file(path, data, readable, writable, append, std)
  local file = setmetatable({
    path = path, data = data, length = #data, tail = {}, pos = 0,
    readable = readable, writable = writable, append = append, std = std,
    dirty = false, closed = false,
  }, FILE_MT)
  files[file] = true
  if path then file_paths[file] = path end
  if writable and path then open_files[file] = true end
  return file
end

local function is_file(value)
  return files[value] == true
end

local function tofile(value, fname)
  if not is_file(value) then
    error(format("bad argument #1 to '%s' (FILE* expected, got %s)", fname, type(value)), 3)
  end
  if value.closed then error('attempt to use a closed file', 3) end
  return value
end

-- Joins the bytes of pending writes at the end into `data`.
local function settle(file)
  if file.tail[1] ~= nil then
    file.data = file.data .. concat(file.tail)
    file.tail = {}
  end
end

local function store(file)
  local path = file_paths[file]
  if file.dirty and path then
    settle(file)
    local ok, message, code = op('write', path, file.data)
    if not ok then return nil, message, code end
    file.dirty = false
  end
  return file
end

FILE_MT.__tostring = function(file)
  if file.closed then return 'file (closed)' end
  return format('file (%p)', file)
end

local function close(file)
  if file.std then return nil, 'cannot close standard file' end
  local ok, message, code = store(file)
  file.closed = true
  open_files[file] = nil
  file.data, file.tail = '', {}
  if not ok then return nil, message, code end
  return true
end

-- Lua runs no hook during a finalizer ('GCTM' in lgc.c), so only the poll
-- in the loop of `concat` stops this work.
local function collect(file)
  local path, data, tail = file_paths[file], rawget(file, 'data'), rawget(file, 'tail')
  if type(path) ~= 'string' or type(data) ~= 'string' or type(tail) ~= 'table'
      or getmetatable(tail) ~= nil then
    return false
  end
  local ok = op('write', path, data .. concat(tail))
  return ok == true
end

FILE_MT.__gc = function(file)
  if rawget(file, 'closed') ~= false or rawget(file, 'std') ~= nil then return end
  local written = rawget(file, 'dirty') ~= true
  if not written then
    local ok, result = pcall(collect, file)
    written = ok and result
  end
  if written then
    rawset(file, 'closed', true)
    open_files[file] = nil
  else
    pending[file] = true
  end
end
FILE_MT.__close = function(file)
  if not file.closed and not file.std then close(file) end
end

local function write_bytes(file, bytes)
  if file.std then return op(file.std, bytes) end
  local at = file.append and file.length or file.pos
  if at > file.length then
    settle(file)
    file.data = file.data .. rep('\0', at - file.length)
    file.length = at
  end
  if at == file.length then
    file.tail[#file.tail + 1] = bytes
  else
    settle(file)
    file.data = sub(file.data, 1, at) .. bytes .. sub(file.data, at + #bytes + 1)
  end
  file.length = (at + #bytes > file.length) and at + #bytes or file.length
  file.pos = at + #bytes
  file.dirty = true
  return true
end

function FILE.write(file, ...)
  file = tofile(file, 'write')
  if not file.writable then return nil, 'Bad file descriptor', 9 end
  local values = pack(...)
  for index = 1, values.n do
    local value = values[index]
    local bytes
    if mathtype(value) == 'integer' then
      bytes = format('%d', value)
    elseif type(value) == 'number' then
      bytes = format('%.14g', value)
    else
      argcheck(type(value) == 'string', index, 'write',
        'string expected, got ' .. type(value))
      bytes = value
    end
    local ok, message, code = write_bytes(file, bytes)
    if not ok then return nil, message, code end
  end
  return file
end

local function read_line(file, keep)
  local data, pos = file.data, file.pos
  if pos >= file.length then return nil end
  local stop = find(data, '\n', pos + 1, true)
  if stop == nil then
    file.pos = file.length
    return sub(data, pos + 1)
  end
  file.pos = stop
  return sub(data, pos + 1, keep and stop or stop - 1)
end

local function skip_sign(data, pos)
  local sign = sub(data, pos, pos)
  return pos + ((sign == '+' or sign == '-') and 1 or 0)
end

local function skip_digits(data, pos, hex)
  while true do
    local digit = byte(data, pos)
    if not digit or not (digit >= 48 and digit <= 57
        or hex and (digit >= 65 and digit <= 70 or digit >= 97 and digit <= 102)) then
      return pos
    end
    pos = pos + 1
  end
end

local function read_number(file)
  local data, start = file.data, file.pos + 1
  -- Scan only the numeric field. The rest of the file can be large.
  while true do
    local space = byte(data, start)
    if not space or not (space == 32 or space >= 9 and space <= 13) then break end
    start = start + 1
  end
  local pos = skip_sign(data, start)
  local prefix = sub(data, pos, pos + 1)
  local hex = prefix == '0x' or prefix == '0X'
  if hex then pos = pos + 2 end
  pos = skip_digits(data, pos, hex)
  if sub(data, pos, pos) == '.' then pos = skip_digits(data, pos + 1, hex) end
  local exponent = sub(data, pos, pos)
  if (hex and (exponent == 'p' or exponent == 'P'))
      or (not hex and (exponent == 'e' or exponent == 'E')) then
    local first = skip_sign(data, pos + 1)
    local last = skip_digits(data, first, false)
    if last > first then pos = last end
  end
  file.pos = pos - 1
  return tonumber(sub(data, start, pos - 1))
end

local function read_one(file, how)
  if type(how) == 'number' then
    local count = math.floor(how)
    if file.pos >= file.length then return nil end
    local bytes = sub(file.data, file.pos + 1, file.pos + count)
    file.pos = file.pos + #bytes
    return bytes
  end
  how = sub(how, 1, 1) == '*' and sub(how, 2, 2) or sub(how, 1, 1)
  if how == 'l' then return read_line(file, false) end
  if how == 'L' then return read_line(file, true) end
  if how == 'a' then
    local bytes = sub(file.data, file.pos + 1)
    file.pos = file.length
    return bytes
  end
  if how == 'n' then return read_number(file) end
  error("bad argument #1 to 'read' (invalid format)", 3)
end

local function read(file, ...)
  if not file.readable then return nil, 'Bad file descriptor', 9 end
  settle(file)
  local formats = pack(...)
  local count = formats.n
  if count == 0 then return read_line(file, false) end
  local results = {}
  for index = 1, count do
    local value = read_one(file, formats[index])
    results[index] = value
    if value == nil then return unpack(results, 1, index) end
  end
  return unpack(results, 1, count)
end

function FILE.read(file, ...) return read(tofile(file, 'read'), ...) end

function FILE.lines(file, ...)
  file = tofile(file, 'lines')
  local formats = pack(...)
  return function()
    if file.closed then error('file is already closed', 2) end
    return read(file, unpack(formats, 1, formats.n))
  end
end

function FILE.seek(file, whence, offset)
  file = tofile(file, 'seek')
  whence = whence or 'cur'
  offset = offset or 0
  local base = ({ set = 0, cur = file.pos, ['end'] = file.length })[whence]
  argcheck(base ~= nil, 2, 'seek', "invalid option '" .. tostring(whence) .. "'")
  if base + offset < 0 then return nil, 'Invalid argument', 22 end
  file.pos = base + offset
  return file.pos
end

function FILE.flush(file) return store(tofile(file, 'flush')) end
function FILE.close(file) return close(tofile(file, 'close')) end
function FILE.setvbuf(file) tofile(file, 'setvbuf') return true end

-- The library io -----------------------------------------------------------

local stdin = new_file(nil, '', true, false, false, nil)
stdin.std = 'stdin'
local stdout = new_file(nil, '', false, true, false, 'stdout')
local stderr = new_file(nil, '', false, true, false, 'stderr')
local default_input, default_output = stdin, stdout

local io = { stdin = stdin, stdout = stdout, stderr = stderr }

function io.open(path, mode)
  path = checkstring(path, 1, 'open')
  mode = mode == nil and 'r' or checkstring(mode, 2, 'open')
  local kind = sub(mode, 1, 1)
  local plus = sub(mode, 2, 2) == '+' and '+' or ''
  local rest = sub(mode, 2 + #plus)
  argcheck((kind == 'r' or kind == 'w' or kind == 'a') and rest == rep('b', #rest),
    2, 'open', 'invalid mode')
  local data = ''
  if kind == 'r' or kind == 'a' then
    local bytes, message, code = op('read', path)
    if bytes then
      data = bytes
    elseif kind == 'r' or code ~= 2 then
      return nil, message, code
    end
  end
  if kind ~= 'r' then
    -- Write the file now, as `fopen` creates or truncates it, so that a
    -- missing permission fails here.
    local ok, message, code = op('write', path, data)
    if not ok then return nil, message, code end
  end
  local file = new_file(path, data, kind == 'r' or plus == '+', kind ~= 'r' or plus == '+',
    kind == 'a', nil)
  return file
end

function io.tmpfile() return new_file(nil, '', true, true, false, nil) end

function io.type(value)
  if not is_file(value) then return nil end
  return value.closed and 'closed file' or 'file'
end

function io.close(file)
  if file == nil then return close(tofile(default_output, 'close')) end
  return close(tofile(file, 'close'))
end

function io.read(...) return read(tofile(default_input, 'read'), ...) end
function io.write(...) return FILE.write(default_output, ...) end

local function select_default(value, mode, current, fname)
  if value == nil then return current end
  if is_file(value) then return tofile(value, fname) end
  local path = checkstring(value, 1, fname)
  local file, message = io.open(path, mode)
  if not file then error(message, 3) end
  return file
end

function io.input(value)
  default_input = select_default(value, 'r', default_input, 'input')
  return default_input
end

function io.output(value)
  default_output = select_default(value, 'w', default_output, 'output')
  return default_output
end

function io.lines(path, ...)
  if path == nil then return FILE.lines(default_input, ...) end
  path = checkstring(path, 1, 'lines')
  local file, message = io.open(path, 'r')
  if not file then error(message, 2) end
  local formats = pack(...)
  local function iterate()
    if file.closed then error('file is already closed', 2) end
    local results = pack(read(file, unpack(formats, 1, formats.n)))
    if results[1] == nil then close(file) end
    return unpack(results, 1, results.n)
  end
  return iterate, nil, nil, file
end

io.popen = not_available('io.popen')

-- The library os -----------------------------------------------------------

local os = {}

function os.getenv(name) return op('getenv', checkstring(name, 1, 'getenv')) end
function os.clock() return op('clock') end
function os.difftime(a, b) return (a - (b or 0)) + 0.0 end
function os.remove(path) return op('remove', checkstring(path, 1, 'remove')) end
function os.rename(from, to)
  return op('rename', checkstring(from, 1, 'rename'), checkstring(to, 2, 'rename'))
end

function os.tmpname()
  local path = op('tmpname')
  if not path then error('unable to generate a unique filename', 2) end
  return path
end

local function field(t, key, default)
  local value = rawget(t, key)
  if value == nil then
    if default == nil then error("field '" .. key .. "' missing in date table", 3) end
    return default
  end
  if mathtype(value) ~= 'integer' then
    local number = tonumber(value)
    if number == nil or math.tointeger(number) == nil then
      error("field '" .. key .. "' is not an integer", 3)
    end
    value = math.tointeger(number)
  end
  return value
end

function os.time(t)
  if t == nil then return op('time') end
  argcheck(type(t) == 'table', 1, 'time', 'table expected, got ' .. type(t))
  local seconds = op('mktime', field(t, 'year'), field(t, 'month'), field(t, 'day'),
    field(t, 'hour', 12), field(t, 'min', 0), field(t, 'sec', 0))
  if seconds == nil then
    error('time result cannot be represented in this installation', 2)
  end
  return seconds
end

function os.date(fmt, time)
  if fmt ~= nil then fmt = checkstring(fmt, 1, 'date') end
  if time ~= nil then
    argcheck(math.tointeger(time) ~= nil, 2, 'date', 'number has no integer representation')
    time = math.tointeger(time)
  end
  local result, at = op('date', fmt, time)
  if result ~= nil then return result end
  if at == nil then error('not enough memory', 0) end
  local stop = find(fmt, '\0', at, true) or #fmt + 1
  argcheck(false, 1, 'date', "invalid conversion specifier '%" .. sub(fmt, at, stop - 1) .. "'")
end

function os.setlocale(locale)
  if locale == nil or locale == '' or locale == 'C' or locale == 'POSIX' then return 'C' end
  return nil
end

function os.execute(command)
  if command == nil then return false end
  error('os.execute is not available in sandboxed mode', 2)
end
os.exit = not_available('os.exit')

-- Loading code through the host --------------------------------------------

local function read_chunk(path)
  local bytes, message = op('read', path)
  if not bytes then return nil, 'cannot open ' .. message end
  -- Lua skips a first line that starts with `#`, and keeps its line break.
  if sub(bytes, 1, 1) == '#' then bytes = sub(bytes, find(bytes, '\n', 1, true) or #bytes + 1) end
  return bytes
end

local function loadfile(path, mode, env)
  if path == nil then return nil, 'the sandbox has no standard input' end
  path = checkstring(path, 1, 'loadfile')
  local bytes, message = read_chunk(path)
  if not bytes then return nil, message end
  if env ~= nil then return load(bytes, '@' .. path, mode or 'bt', env) end
  return load(bytes, '@' .. path, mode or 'bt')
end

local function dofile(path)
  local chunk, message = loadfile(path)
  if not chunk then error(message, 2) end
  return chunk()
end

local package = {
  config = '/\n;\n?\n!\n-\n',
  path = './?.lua;./?/init.lua',
  cpath = '',
  loaded = {},
  preload = {},
}

local function replace(text, old, new)
  local parts, start = {}, 1
  local at = find(text, old, start, true)
  while at do
    parts[#parts + 1] = sub(text, start, at - 1)
    start = at + #old
    at = find(text, old, start, true)
  end
  parts[#parts + 1] = sub(text, start)
  return concat(parts, new)
end

function package.searchpath(name, path, sep, rep_)
  name = checkstring(name, 1, 'searchpath')
  path = checkstring(path, 2, 'searchpath')
  sep = sep == nil and '.' or checkstring(sep, 3, 'searchpath')
  rep_ = rep_ == nil and '/' or checkstring(rep_, 4, 'searchpath')
  if sep ~= '' then name = replace(name, sep, rep_) end
  local tried, start = {}, 1
  repeat
    local stop = find(path, ';', start, true) or #path + 1
    if stop > start then
      local file = replace(sub(path, start, stop - 1), '?', name)
      if op('exists', file) then return file end
      tried[#tried + 1] = "\n\tno file '" .. file .. "'"
    end
    start = stop + 1
  until start > #path + 1
  return nil, concat(tried)
end

local function preload_searcher(name)
  local loader = package.preload[name]
  if loader == nil then return "\n\tno field package.preload['" .. name .. "']" end
  return loader, ':preload:'
end

local function lua_searcher(name)
  local path = package.path
  if type(path) ~= 'string' then error("'package.path' must be a string", 2) end
  local file, tried = package.searchpath(name, path)
  if file == nil then return tried end
  local bytes, message = read_chunk(file)
  if not bytes then
    error(format("error loading module '%s' from file '%s':\n\t%s", name, file, message), 2)
  end
  local chunk, problem = load(bytes, '@' .. file, 't')
  if not chunk then
    error(format("error loading module '%s' from file '%s':\n\t%s", name, file, problem), 2)
  end
  return chunk, file
end

package.searchers = { preload_searcher, lua_searcher }

local function require(name)
  name = checkstring(name, 1, 'require')
  local loaded = package.loaded
  local value = loaded[name]
  if value ~= nil then return value end
  local searchers = package.searchers
  if type(searchers) ~= 'table' then error("'package.searchers' must be a table", 2) end
  local messages = {}
  for _, searcher in ipairs(searchers) do
    local loader, extra = searcher(name)
    if type(loader) == 'function' then
      local result = loader(name, extra)
      if result ~= nil then loaded[name] = result end
      if loaded[name] == nil then loaded[name] = true end
      return loaded[name], extra
    elseif type(loader) == 'string' then
      messages[#messages + 1] = loader
    end
  end
  error(format("module '%s' not found:%s", name, concat(messages)), 2)
end

local globals = _G
globals.io, globals.os, globals.package = io, os, package
globals.require, globals.loadfile, globals.dofile = require, loadfile, dofile
for _, name in ipairs { 'coroutine', 'math', 'string', 'table', 'utf8', 'io', 'os', 'package' } do
  package.loaded[name] = globals[name]
end
package.loaded._G = globals

local control = {}
function control.install(fn) active = fn end
-- Pandoc gives `pandoc.system.cputime` in picoseconds.
function control.cputime() return tointeger(floor(op('clock') * 1e12)) end
function control.close_all()
  local files = {}
  for file in next, open_files do files[#files + 1] = file end
  for file in next, pending do files[#files + 1] = file end
  pending = {}
  for _, file in ipairs(files) do
    if not file.closed then pcall(close, file) end
  end
  default_input, default_output = stdin, stdout
end
return control, FILE_MT
