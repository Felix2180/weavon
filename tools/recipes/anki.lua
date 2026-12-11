-- Writes an Anki TSV deck. Each level-2 heading is the front of a note and the
-- blocks under it are the back. A note with {{c1::...}} is a Cloze note.
-- The note id is the SHA-1 of the deck and the front, so an edit of the back
-- updates the same note in Anki.

local function html(blocks)
  local text = pandoc.write(pandoc.Pandoc(blocks), "html")
  return (text:gsub("[\t\r\n]+", " "):gsub("^%s+", ""):gsub("%s+$", ""))
end

function Pandoc(doc)
  local deck = pandoc.utils.stringify(doc.meta.deck or doc.meta.title or "Weavon")
  local lines = {
    "#separator:tab",
    "#html:true",
    "#guid column:1",
    "#notetype column:2",
    "#deck column:3",
  }
  local front, back = nil, {}
  local function flush()
    if front then
      local front_html = html({ pandoc.Plain(front.content) })
      local back_html = html(back)
      local kind = (front_html .. back_html):match("{{c%d+::") and "Cloze" or "Basic"
      local id = pandoc.utils.sha1(deck .. "\0" .. pandoc.utils.stringify(front)):sub(1, 20)
      table.insert(lines, table.concat({ id, kind, deck, front_html, back_html }, "\t"))
    end
    front, back = nil, {}
  end
  for _, block in ipairs(doc.blocks) do
    if block.t == "Header" and block.level <= 2 then
      flush()
      if block.level == 2 then
        front = block
      end
    elseif front then
      table.insert(back, block)
    end
  end
  flush()
  return pandoc.Pandoc({ pandoc.RawBlock("plain", table.concat(lines, "\n")) })
end
