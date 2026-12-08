local source = debug.getinfo(1, "S").source:gsub("^@", "")
local config_dir = source:match("^(.*)/") or "."
dofile(config_dir .. "/fp.lua")

-- Keep `vm rex` running with the server, so every running VM has a session
-- without a terminal kept open for it. It retries while the server starts,
-- and exits when another copy already holds the lock.
do
  local home = os.getenv("HOME")
  local vm
  for _, path in ipairs({ home .. "/.local/bin/vm", "/usr/local/bin/vm" }) do
    local file = io.open(path, "r")
    if file then file:close(); vm = path; break end
  end
  if vm then
    rex.exec.start({ "sh", "-c", [[
      sleep 1
      i=0
      until "$1" rex; do
        i=$((i + 1))
        [ "$i" -ge 30 ] && exit 1
        sleep 1
      done
    ]], "sh", vm }, { detach = true })
  end
end

-- `vm rex` keeps one Rex session per running VM and records which sessions
-- those are, and where the vm binary is, in ~/.vm/rex.json. Panes and tabs
-- opened in one stay in that VM.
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
    -- Exiting the shell starts a new one instead of closing the pane.
    options = { command = {
      "sh", "-c",
      [[while :; do "$0" run "$1" --no-create --; sleep 1; done]],
      vm, name,
    } },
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


