dofile = nil
loadfile = nil
string.dump = nil
local load_any_mode = load
local type, find, sub, select = type, string.find, string.sub, select
local match, gmatch, gsub = string.match, string.gmatch, string.gsub
local byte, error, tostring = string.byte, error, tostring
local pattern_error = ...

local function string_length(value)
  if type(value) == 'string' then return #value end
  if type(value) == 'number' then return #tostring(value) end
  return 0
end

-- Lua cannot run the instruction hook inside its matcher. Bound the number
-- of starting positions and the choices the matcher can try at each one.
local function check_pattern(subject, pattern, can_anchor)
  local length, size = string_length(subject), string_length(pattern)
  if size > 256 or length > 65536 then error(pattern_error, 3) end
  if type(pattern) ~= 'string' then return end
  local positions = length + 1
  local anchored = can_anchor and byte(pattern, 1) == 94 -- ^
  local base = (size + 1) * (anchored and 1 or positions)
  local work, repeats, i = base, 0, anchored and 2 or 1
  while i <= size do
    local token = byte(pattern, i)
    if token == 37 then -- %
      local escape = byte(pattern, i + 1)
      if escape == 98 then -- %b reads two delimiters and can scan the subject.
        repeats = repeats + 1
        work, i = work * positions, i + 3
      elseif escape and escape >= 48 and escape <= 57 then -- Backreference.
        repeats = repeats + 1
        work, i = work * positions, i + 1
      elseif escape == 102 and byte(pattern, i + 2) == 91 then -- %f[set]
        i = i + 1
      else
        i = i + 1
      end
    elseif token == 91 then -- Character class.
      local start = i
      i = i + (byte(pattern, i + 1) == 94 and 2 or 1)
      repeat
        i = i + (byte(pattern, i) == 37 and 2 or 1)
      until i > size or byte(pattern, i) == 93
      -- A greedy repeat on a single negated literal `[^X]+X` or `[^X]*X`
      -- stops at the first `X` and cannot backtrack.
      local next_op = byte(pattern, i + 1)
      if (next_op == 42 or next_op == 43) and i == start + 3
        and byte(pattern, start + 1) == 94 and byte(pattern, start + 2) ~= 37
        and byte(pattern, i + 2) == byte(pattern, start + 2) then
        i = i + 1
      end
    elseif token == 63 then -- ?
      work = work * 2
    elseif token == 42 or token == 43 or token == 45 then -- *, +, -
      -- A final repeat (or one followed only by `$`) scans its run only on
      -- success. There is no suffix that can fail and make Lua backtrack.
      if i < size and not (i + 1 == size and byte(pattern, size) == 36) then
        repeats = repeats + 1
        work = work * positions
      end
    end
    if (repeats >= 2 and work > 4194304) or (repeats == 1 and length > 32768) or (repeats == 0 and work > 4194304) then
      error(pattern_error, 3)
    end
    i = i + 1
  end
end

string.find = function(subject, pattern, init, plain)
  if not plain then check_pattern(subject, pattern, true) end
  return find(subject, pattern, init, plain)
end
string.match = function(subject, pattern, ...)
  check_pattern(subject, pattern, true)
  return match(subject, pattern, ...)
end
string.gmatch = function(subject, pattern, ...)
  check_pattern(subject, pattern, false)
  return gmatch(subject, pattern, ...)
end
string.gsub = function(subject, pattern, ...)
  check_pattern(subject, pattern, true)
  return gsub(subject, pattern, ...)
end

load = function(chunk, chunkname, mode, ...)
  local text_mode = 't'
  if type(mode) == 'string' and not find(mode, 't', 1, true) then
    if type(chunk) ~= 'string' then
      text_mode = ''
    elseif sub(chunk, 1, 1) ~= '\27' then
      return nil, "attempt to load a text chunk (mode is '" .. mode .. "')"
    end
  end
  if select('#', ...) == 0 then
    return load_any_mode(chunk, chunkname, text_mode)
  end
  return load_any_mode(chunk, chunkname, text_mode, ...)
end

-- `print` of Lua writes to the standard output of the process. In these
-- modes it gives its line to the function that the returned function sets,
-- which a filter sets to the host of the conversion. With no such function
-- the line goes nowhere.
local concat, pack, output = table.concat, table.pack, nil
print = function(...)
  local parts = pack(...)
  for index = 1, parts.n do parts[index] = tostring(parts[index]) end
  if output then output(concat(parts, '\t', 1, parts.n) .. '\n') end
end
return function(write) output = write end
