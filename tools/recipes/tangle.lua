-- Writes each fenced code block that has a `file` attribute to that file.
-- Blocks with the same file join in document order. With -M tangle-check the
-- filter writes nothing and fails when a file differs from the document.

local function safe(path)
  return not (path:match("^/") or path:match("^%a:") or path:match("^\\")
    or ("/" .. path .. "/"):match("[/\\]%.%.[/\\]"))
end

local function read(path)
  local handle = io.open(path, "rb")
  if not handle then
    return nil
  end
  local text = handle:read("a")
  handle:close()
  return text
end

function Pandoc(doc)
  local order, files = {}, {}
  doc:walk({
    CodeBlock = function(block)
      local path = block.attributes.file
      if not path then
        return nil
      end
      if not safe(path) then
        error("tangle: the path " .. path .. " leaves the current folder")
      end
      if not files[path] then
        files[path] = {}
        table.insert(order, path)
      end
      table.insert(files[path], block.text)
    end,
  })

  local check = doc.meta["tangle-check"] == true
  local report, drift = {}, {}
  for _, path in ipairs(order) do
    local text = table.concat(files[path], "\n\n") .. "\n"
    local current = read(path)
    if current == text then
      table.insert(report, "same " .. path)
    elseif check then
      table.insert(drift, path)
      table.insert(report, "differs " .. path)
    else
      local folder = pandoc.path.directory(path)
      if folder ~= "." then
        pandoc.system.make_directory(folder, true)
      end
      local handle = assert(io.open(path, "wb"))
      handle:write(text)
      handle:close()
      table.insert(report, "wrote " .. path)
    end
  end
  if #drift > 0 then
    error("tangle: these files differ from the document: " .. table.concat(drift, ", "))
  end
  return pandoc.Pandoc({ pandoc.RawBlock("plain", table.concat(report, "\n")) })
end
