-- The `vm` tool writes its running VMs into ~/.ssh/config as `Host vm-NAME`.
-- Declare each one as a Rex host so it shows up in the remotes list.
local file = io.open(os.getenv("HOME") .. "/.ssh/config", "r")

if file then
  for line in file:lines() do
    local name = line:match("^Host%s+(%S+)")

    if name and name:match("^vm-") then
      rex.host{ label = name, endpoint = "ssh://" .. name }
    end
  end

  file:close()
end

local source = debug.getinfo(1, "S").source:gsub("^@", "")
local config_dir = source:match("^(.*)/") or "."
dofile(config_dir .. "/fp.lua")
