-- Writes a word count and a reading time for each level-1 chapter.
-- Set the reading speed with -M words-per-minute=N (default 238).

function Pandoc(doc)
  local speed = tonumber(pandoc.utils.stringify(doc.meta["words-per-minute"] or "238")) or 238
  local chapters, current = {}, nil
  for _, block in ipairs(doc.blocks) do
    if block.t == "Header" and block.level == 1 then
      current = { title = pandoc.utils.stringify(block), words = 0 }
      table.insert(chapters, current)
    elseif current then
      local text = pandoc.utils.stringify(pandoc.Pandoc({ block }))
      for _ in text:gmatch("%S+") do
        current.words = current.words + 1
      end
    end
  end
  local lines = { "| Chapter | Words | Minutes |", "| --- | ---: | ---: |" }
  local total = 0
  for _, chapter in ipairs(chapters) do
    total = total + chapter.words
    table.insert(lines, string.format("| %s | %d | %d |", (chapter.title:gsub("|", "\\|")), chapter.words, math.ceil(chapter.words / speed)))
  end
  table.insert(lines, string.format("| Total | %d | %d |", total, math.ceil(total / speed)))
  return pandoc.Pandoc({ pandoc.RawBlock("plain", table.concat(lines, "\n")) })
end
