-- Slack has no headings, so a heading becomes a bold line. The characters &, <
-- and > become &amp;, &lt; and &gt;, as the Slack message format requires.

local function escape(text)
  return (text:gsub("&", "&amp;"):gsub("<", "&lt;"):gsub(">", "&gt;"))
end

local function raw(text)
  return pandoc.RawInline("plain", text)
end

local QUOTES = { DoubleQuote = { "“", "”" }, SingleQuote = { "‘", "’" } }

local render

local function inlines(list)
  local out = {}
  for _, el in ipairs(list) do
    out[#out + 1] = render(el)
  end
  return table.concat(out)
end

render = function(el)
  if el.t == "RawInline" then
    return el.text
  elseif el.t == "Str" or el.t == "Math" then
    return escape(el.text)
  elseif el.t == "Space" or el.t == "SoftBreak" then
    return " "
  elseif el.t == "LineBreak" then
    return "\n"
  elseif el.t == "Quoted" then
    local marks = QUOTES[el.quotetype]
    return marks[1] .. inlines(el.content) .. marks[2]
  elseif el.content then
    return inlines(el.content)
  end
  return escape(pandoc.utils.stringify(el))
end

local function wrap(mark)
  return function(el)
    return raw(mark .. inlines(el.content) .. mark)
  end
end

return {
  {
    Str = function(el)
      return raw(escape(el.text))
    end,
    Strong = wrap("*"),
    Emph = wrap("_"),
    Strikeout = wrap("~"),
    Code = function(el)
      return raw("`" .. escape(el.text) .. "`")
    end,
    Link = function(el)
      return raw("<" .. el.target .. "|" .. inlines(el.content) .. ">")
    end,
    Header = function(el)
      return pandoc.Para({ raw("*" .. inlines(el.content) .. "*") })
    end,
    BlockQuote = function(el)
      local text = pandoc.write(pandoc.Pandoc(el.content), "plain", { wrap_text = "wrap-none" })
      return pandoc.RawBlock("plain", (("> " .. text:gsub("%s+$", "")):gsub("\n", "\n> "):gsub("> \n", ">\n")))
    end,
    CodeBlock = function(el)
      return pandoc.RawBlock("plain", "```\n" .. escape(el.text) .. "\n```")
    end,
  },
}
