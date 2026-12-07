local source = debug.getinfo(1, "S").source:gsub("^@", "")
local config_dir = source:match("^(.*)/") or "."
dofile(config_dir .. "/fp.lua")

-- `vm rex` keeps one Rex session per running VM and records which sessions
-- those are, and where the vm binary is, in ~/.vm/rex.json. Panes and tabs
-- opened in one stay in that VM, and "Open VM Screen" adds the host's
-- interactive viewer as a tab in the same session.
local function vm_for(session_id)
  local home = os.getenv("VM_HOME") or os.getenv("HOME") .. "/.vm"
  local file = io.open(home .. "/rex.json", "r")
  if file == nil then return nil end
  local text = file:read("*a")
  file:close()
  local ok, state = pcall(rex.json.decode, text)
  if not ok or type(state) ~= "table" or not state.vm then return nil end
  for name, id in pairs(state.sessions or {}) do
    if id == session_id then return name, state.vm end
  end
end

local function pane_layout(session_id)
  local name, vm = vm_for(session_id)
  if name == nil then
    return rex.layout.block{ flavor = "com.superlogical.terminal.shell" }
  end
  return rex.layout.block{
    flavor = "com.superlogical.terminal.shell",
    label = name,
    options = { command = { vm, "run", name, "--no-create", "--" } },
  }
end

rex.action{
  name = "vm_split",
  title = "Split Pane",
  args = { direction = "string" },
  run = function(ctx, args)
    local result, err = rex.session.new_split{
      direction = args.direction == "down" and "vertical" or "horizontal",
      side = "after",
      focus = true,
      layout = pane_layout(ctx.session_id),
    }
    if err ~= nil then error(err, 0) end
    return result
  end,
}
rex.bind("cmd+d", "vm_split", { direction = "right" })
rex.bind("shift+cmd+d", "vm_split", { direction = "down" })

rex.action{
  name = "vm_tab",
  title = "New Tab",
  run = function(ctx)
    local result, err = rex.session.new_window{ layout = pane_layout(ctx.session_id) }
    if err ~= nil then error(err, 0) end
    return result
  end,
}
rex.bind("cmd+t", "vm_tab")


