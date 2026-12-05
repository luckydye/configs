local home = os.getenv("HOME")
local configs = os.getenv("CONFIGS_DIR") or home .. "/configs"
local root = os.getenv("FP_ROOT") or home .. "/source"
local fp_bin = configs .. "/fp/target/release/fp"
local fp_shim = configs .. "/bin/bin/fp"
local fp_session = configs .. "/bin/bin/fp-session"

local function trim(text)
  return (text or ""):gsub("^%s+", ""):gsub("%s+$", "")
end

local function run(argv, opts)
  opts = opts or {}
  opts.timeout = opts.timeout or 20
  local result, err = rex.exec(argv, opts)
  if result == nil then
    error(err or ("could not run " .. argv[1]), 0)
  end
  if not result.ok then
    local message = trim(result.stderr)
    if message == "" then message = trim(result.stdout) end
    if message == "" then
      message = table.concat(argv, " ") .. " failed (exit " .. tostring(result.code) .. ")"
    end
    error(message, 0)
  end
  return result
end

local function git(project, args, opts)
  local argv = { "git", "-C", project.path }
  for _, arg in ipairs(args) do argv[#argv + 1] = arg end
  return run(argv, opts)
end

local function load_projects()
  local result = run({ fp_bin, "--list" })
  local projects = {}
  for line in result.stdout:gmatch("[^\n]+") do
    local path, label, branch, changes, last_commit =
      line:match("^(.-)\t(.-)\t(.-)\t(.-)\t(.*)$")
    if path then
      projects[#projects + 1] = {
        path = path,
        label = label,
        branch = branch,
        changes = tonumber(changes) or 0,
        last_commit = tonumber(last_commit) or 0,
      }
    end
  end
  return projects
end

local function pick_project(title)
  local projects = load_projects()
  if #projects == 0 then
    error("No projects under " .. root, 0)
  end
  local items, by_id = {}, {}
  for _, project in ipairs(projects) do
    local changes = project.changes
    local detail = nil
    if changes > 0 then
      detail = "●" .. changes
    end
    local subtitle = project.branch
    if changes > 0 then
      subtitle = subtitle .. " · " .. changes .. (changes == 1 and " change" or " changes")
    end
    items[#items + 1] = {
      id = project.path,
      title = project.label,
      subtitle = subtitle,
      icon = "folder",
      detail = detail,
    }
    by_id[project.path] = project
  end

  local id, why = rex.ui.pick({
    title = title,
    placeholder = "Filter projects",
    items = items,
  })
  if id == nil then return nil, why end
  return by_id[id], nil
end

local function changed_files(project)
  local result = git(project, { "status", "--porcelain" })
  local items = {}
  for line in result.stdout:gmatch("[^\n]+") do
    local status = line:sub(1, 2)
    local path = line:sub(4)
    local arrow = path:find(" -> ", 1, true)
    if arrow then path = path:sub(arrow + 4) end
    if path:sub(1, 1) == '"' and path:sub(-1) == '"' then
      path = path:sub(2, -2)
    end
    items[#items + 1] = {
      id = path,
      title = path,
      icon = "document",
      detail = trim(status),
    }
  end
  return items
end

local function pick_files(project, title, confirm)
  local items = changed_files(project)
  if #items == 0 then
    error("No changes in " .. project.label, 0)
  end
  return rex.ui.pick({
    title = title,
    placeholder = "Filter changed files",
    multiple = true,
    confirm = confirm,
    items = items,
  })
end

local function stage_files(project)
  local files = pick_files(project, "fp: Stage files", "Stage")
  if files == nil or #files == 0 then return end
  local args = { "add", "--" }
  for _, path in ipairs(files) do args[#args + 1] = path end
  git(project, args)
end

local function unstage_all(project)
  git(project, { "reset", "HEAD", "--", "." })
end

local function stash_all(project)
  git(project, { "stash", "push", "--include-untracked" })
end

local function commit_staged(project)
  local message, why = rex.ui.input({
    title = "fp: Commit staged changes",
    placeholder = "Commit message",
    confirm = "Commit",
  })
  if message == nil then return end
  if trim(message) == "" then error("Commit message is empty", 0) end
  git(project, { "commit", "-m", message })
end

local function amend_commit(project)
  local message, why = rex.ui.input({
    title = "fp: Amend last commit",
    placeholder = "Leave empty to keep the message",
    confirm = "Amend",
  })
  if message == nil then return end
  if message == "" then
    git(project, { "commit", "--amend", "--no-edit" })
  else
    git(project, { "commit", "--amend", "-m", message })
  end
end

local function checkout_branch(project)
  local result = git(project, {
    "for-each-ref",
    "--format=%(refname:short)",
    "refs/heads",
  })
  local items = {}
  for line in result.stdout:gmatch("[^\n]+") do
    items[#items + 1] = {
      id = line,
      title = line,
      icon = "branch",
      detail = line == project.branch and "current" or nil,
    }
  end
  if #items == 0 then error("No local branches", 0) end
  local branch, why = rex.ui.pick({
    title = "fp: Checkout branch",
    placeholder = "Filter branches",
    items = items,
  })
  if branch == nil or branch == project.branch then return end
  git(project, { "switch", "--", branch })
end

local function open_session(project)
  local handle, err = rex.exec.start({ fp_session, project.path }, {
    detach = true,
    stdout = false,
    stderr = false,
  })
  if handle == nil then error(err, 0) end
end

local function open_terminal(project)
  local window, err = rex.session.new_window({
    layout = rex.layout.block({
      flavor = "com.superlogical.terminal.shell",
      options = { cwd = project.path },
    }),
  })
  if window == nil then error(err, 0) end
end

local function open_picker()
  local window, err = rex.session.new_window({
    layout = rex.layout.block({
      flavor = "com.superlogical.terminal.shell",
      options = { command = { fp_shim }, cwd = root },
    }),
  })
  if window == nil then error(err, 0) end
end

rex.action({
  name = "fp_picker",
  title = "fp: Open Picker",
  description = "Open the fp project picker in a new window.",
  category = "fp",
  keywords = "projects git review commits branches stash",
  run = function()
    open_picker()
  end,
})

rex.action({
  name = "fp_session",
  title = "fp: Open Session…",
  description = "Pick a project and start its VM/Rex session.",
  category = "fp",
  keywords = "vm rex session project",
  run = function()
    local project = pick_project("fp: Open session")
    if project == nil then return end
    open_session(project)
    return { project = project.path }
  end,
})

rex.action({
  name = "fp_terminal",
  title = "fp: Open Terminal…",
  description = "Pick a project and open a local terminal there.",
  category = "fp",
  keywords = "shell terminal project directory",
  run = function()
    local project = pick_project("fp: Open terminal")
    if project == nil then return end
    open_terminal(project)
    return { project = project.path }
  end,
})

rex.action({
  name = "fp_git",
  title = "fp: Git Actions…",
  description = "Pick a project, then run one of its git actions.",
  category = "fp",
  keywords = "fetch pull push stage commit amend stash checkout branch",
  run = function()
    local project = pick_project("fp: Git actions")
    if project == nil then return end

    local actions = {
      { id = "fetch", title = "Fetch", icon = "globe" },
      { id = "pull", title = "Pull", icon = "globe" },
      { id = "push", title = "Push", icon = "globe" },
      { id = "stage", title = "Stage changes…", icon = "plus" },
      { id = "unstage", title = "Unstage all", icon = "tag" },
      { id = "commit", title = "Commit staged changes…", icon = "tag" },
      { id = "amend", title = "Amend last commit…", icon = "tag" },
      { id = "stash", title = "Stash all changes", icon = "package" },
      { id = "branch", title = "Checkout branch…", icon = "branch" },
      { id = "session", title = "Open session", icon = "server" },
      { id = "terminal", title = "Open terminal", icon = "terminal" },
    }
    local action, why = rex.ui.pick({
      title = "fp: " .. project.label,
      placeholder = "Filter actions",
      items = actions,
    })
    if action == nil then return end

    if action == "fetch" then
      git(project, { "fetch", "--all", "--prune" })
    elseif action == "pull" then
      git(project, { "pull" })
    elseif action == "push" then
      git(project, { "push" })
    elseif action == "stage" then
      stage_files(project)
    elseif action == "unstage" then
      unstage_all(project)
    elseif action == "commit" then
      commit_staged(project)
    elseif action == "amend" then
      amend_commit(project)
    elseif action == "stash" then
      stash_all(project)
    elseif action == "branch" then
      checkout_branch(project)
    elseif action == "session" then
      open_session(project)
    elseif action == "terminal" then
      open_terminal(project)
    end

    return { project = project.path, action = action }
  end,
})
