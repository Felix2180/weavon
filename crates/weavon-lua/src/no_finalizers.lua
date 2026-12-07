local setmetatable, rawget, type, error, message = setmetatable, rawget, type, error, ...
_G.setmetatable = function(value, metatable)
  if type(metatable) == 'table' and rawget(metatable, '__gc') ~= nil then
    error(message, 2)
  end
  return setmetatable(value, metatable)
end
