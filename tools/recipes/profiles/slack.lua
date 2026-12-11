-- Writes Slack mrkdwn text: *bold*, _italic_, ~strike~ and <URL|text> links.
-- Slack has no headings, so a heading becomes a bold line. The characters &, <
-- and > become &amp;, &lt; and &gt;, as the Slack message format requires.

local function escape(text)
  return (text:gsub("&", "&amp;"):gsub("<", "&lt;"):gsub(">", "&gt;"))
end

local function raw(text)
  return pandoc.RawInline("plain", text)
end

local function wrap(mark)
  return function(el)
    return raw(mark .. escape(pandoc.utils.stringify(el)) .. mark)
  end
end

local function header(el)
  return pandoc.Para({ raw("*" .. escape(pandoc.utils.stringify(el)) .. "*") })
end

local function link(el)
  return raw("<" .. el.target .. "|" .. escape(pandoc.utils.stringify(el.content)) .. ">")
end

local function text(el)
  return raw(escape(el.text))
end

return {
  { Strong = wrap("*"), Emph = wrap("_"), Strikeout = wrap("~"), Link = link, Header = header },
  { Str = text },
}
