-- What the Kalipso program changes in wezterm-config's wezterm.lua, which is base.lua here.
local wezterm = require 'wezterm'
local act = wezterm.action
-- Not require: its search path ignores --config-file, so it wouldn't look next to this file.
local config = dofile(wezterm.config_dir .. '/base.lua')

config.font_dirs = { 'fonts' } -- Relative to this file.
config.check_for_updates = false -- It would point at WezTerm's releases, not Kalipso's.
-- The login shell, through kalipso-cli, which puts the git branch in its prompt as in its Terminal
-- tabs. Without kalipso-cli, just the login shell. /bin/bash isn't everywhere.
config.default_prog = {
  'sh',
  '-c',
  'k=$HOME/.local/bin/kalipso-cli; [ -x "$k" ] || k=$(command -v kalipso-cli) && exec "$k" --shell; exec "${SHELL:-/bin/sh}" -l',
}
-- The padding around kalipso-cli is worked out from the window's size, see `fit`.
-- Lets kalipso-cli tell Shift+Enter from Enter, for new lines in Claude. Only programs that ask get it.
config.enable_kitty_keyboard = true

-- kalipso-cli asks the window for things through user variables:
--   KALIPSO_OPACITY  the window's opacity in percent, from the Layout popover.
--   KALIPSO_THEME    the theme kalipso-cli wears, for the window's other panes, its splits, to
--                    wear it too: the number of one of base.lua's, 0 for none, or else its
--                    colors, background, foreground and cursor, then a gradient's from the top.
--   KALIPSO_DO       `split Up|Down|Left|Right`, `tab`, `window`, `next`, `previous`,
--                    `fullscreen` (Alt+Enter's) or `quit` (all the tabs), then a count, so asking the same again is still a change.
--                    Also what its tab row and their menu ask of a tab, by a pane in it, or
--                    else of the tab in front: `activate`, `move <pane> <place>`, `reopen`,
--                    `duplicate`, `rename` and `close`.
--   KALIPSO_EDGE     `first` or `last` when Alt+← or Alt+→ would walk out of its tabs.
--   KALIPSO_SPLIT    `above` or `below`, the half of its split Terminal pane that has the focus,
--                    where Alt+↓ or Alt+↑ goes to the other half rather than out of Kalipso.
--   KALIPSO_ROOT     its project's folder, and KALIPSO_UNSAVED `1` while it has unsaved files,
--                    for the tabs the windows keep, see `remember`.
--   KALIPSO_TABS     `1` while it draws the window's tabs on its top row, from what `remember`
--                    writes, so a right-click on one opens their menu: WezTerm's own tab bar
--                    hides while that tab is in front. WezTerm's right-click shows its tab list.
-- Opacity and theme are also read on each status update: one set as the window opens comes
-- before it listens.
local themes = {} -- The theme each window was given last, to give it only once.

local shared = config.colors or {} -- base.lua's first theme, whose ANSI colors every theme has.
-- `part` of color `b` mixed into color `a`, both as #RRGGBB.
local function mix(a, b, part)
  local out = '#'
  for i = 2, 6, 2 do
    local x, y = tonumber(a:sub(i, i + 1), 16), tonumber(b:sub(i, i + 1), 16)
    out = out .. string.format('%02X', math.floor(x + (y - x) * part + 0.5))
  end
  return out
end
-- A theme base.lua hasn't got, from KALIPSO_THEME's colors, as base.lua makes its own, and its
-- gradient if it has one. Nil for a number.
local function theme_of(spec)
  local c = {}
  for hex in spec:gmatch '#%x%x%x%x%x%x' do
    c[#c + 1] = hex
  end
  if #c < 3 then
    return nil
  end
  local background, foreground, cursor = c[1], c[2], c[3]
  local selection = mix(background, cursor, 0.3)
  local gradient = #c > 3 and { orientation = 'Vertical', colors = { table.unpack(c, 4) } } or nil
  return {
    background = background,
    foreground = foreground,
    cursor_bg = cursor,
    cursor_fg = background,
    cursor_border = cursor,
    selection_bg = selection,
    selection_fg = '#FFFFFF',
    split = cursor,
    ansi = shared.ansi,
    brights = shared.brights,
    tab_bar = {
      background = background,
      active_tab = { bg_color = selection, fg_color = foreground, intensity = 'Bold' },
      inactive_tab = { bg_color = background, fg_color = '#888888' },
      inactive_tab_hover = { bg_color = selection, fg_color = foreground },
      new_tab = { bg_color = background, fg_color = foreground },
    },
  }, gradient
end

-- base.lua's themes have no gradient: one picked, from kalipso-cli or Alt+1…0, takes it away.
for i = 1, 10 do
  wezterm.on('trigger-theme-' .. i, function(window)
    local overrides = window:get_config_overrides() or {}
    if overrides.window_background_gradient then
      overrides.window_background_gradient = nil
      window:set_config_overrides(overrides)
    end
  end)
end

-- The window holds whole rows, so what's left of them is the margin over kalipso-cli's top
-- borders and under its footer. It's split evenly between the two, and is at least `least`
-- pixels on each: as many rows as fit with that, and a little room at both edges. A fixed padding
-- would put the leftover under the footer. The tab bar is a row high, so it changes nothing.
-- The sides get as many columns as leave them closest to that margin, also split evenly.
local least = 4
local function fit(window, pane)
  local dims = pane:get_dimensions()
  if not config.window_padding or dims.viewport_rows == 0 or dims.cols == 0 then
    return
  end
  local size = window:get_dimensions()
  local row = dims.pixel_height / dims.viewport_rows
  local spare = math.floor((size.pixel_height - 2 * least) % row) + 2 * least
  local top, bottom = spare // 2, spare - spare // 2
  local column = dims.pixel_width / dims.cols
  local columns = math.floor((size.pixel_width - 2 * top) / column + 0.5)
  spare = math.floor(size.pixel_width - columns * column)
  if spare < 2 * least then
    spare = math.floor(spare + column)
  end
  local left, right = spare // 2, spare - spare // 2
  local overrides = window:get_config_overrides() or {}
  local now = overrides.window_padding or {}
  if now.top ~= top or now.bottom ~= bottom or now.left ~= left or now.right ~= right then
    overrides.window_padding = { left = left, right = right, top = top, bottom = bottom }
    window:set_config_overrides(overrides)
  end
end
wezterm.on('window-resized', fit)

-- WezTerm's own tab bar starts hidden, as a window opens on tabs whose kalipso-cli draws them,
-- and `follow` shows it, as base.lua has it, once the tab in front doesn't. A window shows before
-- `follow` first runs, which would show both rows for a moment, then move everything up one.
local tab_bar = config.enable_tab_bar ~= false
config.enable_tab_bar = false
-- The panes reopened for a project as Kalipso starts: their kalipso-cli draws the tabs once it
-- runs, so until it says, the bar stays hidden.
local starting = {}

local function follow(window, pane)
  fit(window, pane) -- Also when the font's size changes, which isn't a resize.
  local vars = pane:get_user_vars()
  local overrides = window:get_config_overrides() or {}
  local front, drawn = window:active_tab(), false
  for _, each in ipairs(front and front:panes() or {}) do
    local tabs = each:get_user_vars().KALIPSO_TABS
    drawn = drawn or tabs == '1' or (tabs == nil and starting[each:pane_id()] == true)
  end
  local bar = tab_bar and not drawn
  if overrides.enable_tab_bar ~= bar then
    overrides.enable_tab_bar = bar
    window:set_config_overrides(overrides)
  end
  local percent = tonumber(vars.KALIPSO_OPACITY)
  if percent and overrides.window_background_opacity ~= percent / 100 then
    overrides.window_background_opacity = percent / 100
    window:set_config_overrides(overrides)
  end
  local theme, id = vars.KALIPSO_THEME, window:window_id()
  if theme and themes[id] ~= theme then
    themes[id] = theme
    local colors, gradient = theme_of(theme)
    if colors or theme == '0' then
      overrides.colors = colors
      overrides.window_background_gradient = gradient
      window:set_config_overrides(overrides)
    else
      wezterm.emit('trigger-theme-' .. theme, window, pane) -- base.lua's Alt+1…0.
    end
  end
end

local unix = not wezterm.target_triple:find 'windows'
-- A new kalipso-cli on its welcome, to pick the project it opens: a project of its own, with its
-- own session. The window's program finds it the same way.
local welcome = {
  args = { 'sh', '-c', 'PATH="$HOME/.local/bin:$PATH" exec kalipso-cli' },
  cwd = wezterm.home_dir,
  set_environment_variables = { KALIPSO_WELCOME = '1' },
}

-- The tabs of Kalipso's windows, kept for its next start: kalipso-cli's `session::window_file`,
-- next to its settings. A list of windows, each with its tabs and which one is active. A project
-- tab is kept by its folder, which its kalipso-cli tells, and a shell's by where it is. A tab on
-- the welcome isn't kept. kalipso-cli's Ctrl+Q reads it too, for the other tabs.
local config_home = os.getenv 'XDG_CONFIG_HOME'
if not config_home or config_home == '' then
  config_home = wezterm.home_dir .. '/.config'
end
local record = config_home .. '/kalipso/window.json'
local written -- What was last written, to write only changes.
local leaving -- Set when kalipso-cli quits them all, to keep the tabs they were.

-- Each pane's tab as last written down, and the tabs closed since Kalipso started, the last last,
-- for Ctrl+Shift+R. A project's tab keeps its folder while its kalipso-cli quits, see below.
local seen, closed = {}, {}

-- Writes `windows` down as the record, if they changed.
local function write(windows)
  local json = wezterm.json_encode(windows)
  local file = json ~= written and io.open(record .. '.tmp', 'w')
  if file then
    file:write(json)
    file:close()
    os.rename(record .. '.tmp', record)
    written = json
  end
end

-- Writes down the tabs as they are now, each with the title its tab shows and, for a project,
-- what its agents are doing, for kalipso-cli to draw them. Run on status updates, about once a
-- second, so a tab closed is dropped and the tabs a closed window had stay written.
-- ponytail: kalipso-cli clears its user vars just before it exits, so a tab written down in that
-- moment is kept as a shell in its folder. Telling kalipso-cli's process apart would fix it.
local function remember()
  if not unix or leaving then
    return
  end
  local windows, now = {}, {}
  for _, window in ipairs(wezterm.mux.all_windows()) do
    local tabs, active = {}, 0
    for _, info in ipairs(window:tabs_with_info()) do
      local tab, title
      for _, pane in ipairs(info.tab:panes()) do
        local vars = pane:get_user_vars()
        if (vars.KALIPSO_ROOT or '') ~= '' then
          local unsaved = vars.KALIPSO_UNSAVED == '1'
          tab = { pane = pane:pane_id(), root = vars.KALIPSO_ROOT, unsaved = unsaved, agents = vars.KALIPSO_AGENTS }
          title = pane:get_title()
        elseif vars.KALIPSO == '1' and not tab then
          tab, title = { pane = pane:pane_id(), welcome = true }, pane:get_title()
        end
      end
      if not tab then
        local pane = info.tab:active_pane()
        local cwd = pane:get_current_working_dir()
        tab, title = { pane = pane:pane_id(), cwd = cwd and cwd.file_path }, pane:get_title()
      end
      local named = info.tab:get_title()
      tab.title = named ~= '' and named or title
      tabs[#tabs + 1] = tab
      now[tab.pane] = tab
      if info.is_active then
        active = #tabs - 1
      end
    end
    if #tabs > 0 then
      windows[#windows + 1] = { active = active, tabs = tabs }
    end
  end
  for id, tab in pairs(seen) do
    if not now[id] then
      if tab.root or tab.cwd then
        closed[#closed + 1] = tab
        if #closed > 20 then
          table.remove(closed, 1)
        end
      end
      seen[id] = nil
    end
  end
  for id, tab in pairs(now) do
    if tab.root or not (seen[id] and seen[id].root) then
      seen[id] = tab
    end
  end
  write(windows)
end

-- How to open a tab written down by `remember` again: a project's kalipso-cli in its folder,
-- afresh when `fresh`, as a second tab on a project starts, or a shell in its folder. Nil when
-- the folder is gone.
local function spawn_of(tab, fresh)
  local dir = tab.root or tab.cwd
  if type(dir) ~= 'string' or not pcall(wezterm.read_dir, dir) then
    return nil
  end
  local spawn = { cwd = dir } -- A shell.
  if tab.root then
    spawn.args = { 'sh', '-c', 'PATH="$HOME/.local/bin:$PATH" exec kalipso-cli "$1"', 'sh', dir }
    if fresh then
      spawn.set_environment_variables = { KALIPSO_FRESH = '1' }
    end
  end
  return spawn
end

-- The tab that holds the pane `id`, and its kalipso-cli's pane if it runs a project.
local function tab_of(id)
  for _, window in ipairs(wezterm.mux.all_windows()) do
    for _, tab in ipairs(window:tabs()) do
      for _, pane in ipairs(tab:panes()) do
        if pane:pane_id() == id then
          return tab
        end
      end
    end
  end
end
local function project_of(tab)
  for _, pane in ipairs(tab:panes()) do
    if (pane:get_user_vars().KALIPSO_ROOT or '') ~= '' then
      return pane
    end
  end
end
local function is_open(root)
  for _, window in ipairs(wezterm.mux.all_windows()) do
    for _, tab in ipairs(window:tabs()) do
      local project = project_of(tab)
      if project and project:get_user_vars().KALIPSO_ROOT == root then
        return true
      end
    end
  end
  return false
end

-- Alt+R names the tab as base.lua's does, but an empty name gives it back the project's. Ctrl+C
-- leaves it as it was: the prompt takes Esc as a key, not as cancel.
local rename = act.PromptInputLine {
  description = 'Rename tab (empty for its own name, Ctrl+C to cancel)',
  action = wezterm.action_callback(function(window, _, line)
    if line then
      window:active_tab():set_title(line)
    end
  end),
}

-- What the tabs' menu does, on kalipso-cli's tab row and by keys. Each takes the GUI window and
-- the tab, which those that show something bring to the front first.
local tabs = {}
-- Ctrl+Shift+R: the tab closed last, with its project or in its folder.
function tabs.reopen(window, tab)
  while #closed > 0 do
    local kept = table.remove(closed)
    local spawn = spawn_of(kept, kept.root and is_open(kept.root))
    if spawn then
      return window:perform_action(act.SpawnCommandInNewTab(spawn), tab:active_pane())
    end
  end
end
-- Ctrl+Shift+D: a new tab on the same project, which starts afresh and leaves the project's
-- saved session to the first, or a shell in the same folder, or another welcome.
function tabs.duplicate(window, tab)
  local project, spawn = project_of(tab), nil
  if project then
    spawn = spawn_of({ root = project:get_user_vars().KALIPSO_ROOT }, true)
  elseif tab:active_pane():get_user_vars().KALIPSO == '1' then
    spawn = welcome
  else
    local cwd = tab:active_pane():get_current_working_dir()
    spawn = { cwd = cwd and cwd.file_path }
  end
  if spawn then
    window:perform_action(act.SpawnCommandInNewTab(spawn), tab:active_pane())
  end
end
function tabs.rename(window, tab)
  tab:activate()
  window:perform_action(rename, tab:active_pane())
end
-- Ctrl+Shift+W: a project's by its kalipso-cli, which first asks about unsaved files and open
-- Terminal tabs, as Ctrl+Q does, and the rest as WezTerm closes them.
function tabs.close(window, tab)
  tab:activate()
  local project = project_of(tab)
  if project then
    -- Ctrl+Shift+W as the kitty keyboard protocol writes it. WezTerm's SendKey would send a plain
    -- Ctrl+W, which kalipso-cli leaves to the Terminal tab's program.
    project:send_text '\x1b[119;6u'
  else
    window:perform_action(act.CloseCurrentTab { confirm = true }, tab:active_pane())
  end
end
function tabs.activate(_, tab)
  tab:activate()
end
-- Dragged on kalipso-cli's tab row to `place`, counted from 0.
function tabs.move(window, tab, place)
  tab:activate()
  window:perform_action(act.MoveTab(place), tab:active_pane())
end

wezterm.on('update-status', function(window, pane)
  follow(window, pane)
  remember()
  -- WezTerm only runs update-status again, a second later, once a status is set.
  window:set_right_status ''
end)
wezterm.on('user-var-changed', function(window, pane, name, value)
  follow(window, pane)
  if name ~= 'KALIPSO_DO' then
    return
  end
  local what, side = value:match '^(%a+) ?(%a*)'
  if what == 'split' then
    window:perform_action(act.SplitPane { direction = side, size = { Percent = 50 } }, pane)
  elseif what == 'tab' and unix then
    window:perform_action(act.SpawnCommandInNewTab(welcome), pane)
  elseif what == 'window' and unix then
    window:perform_action(act.SpawnCommandInNewWindow(welcome), pane)
  elseif what == 'quit' and unix then
    -- Kalipso quit from one of its tabs, which has asked about unsaved files. Their sessions are
    -- saved as they change, so this only keeps the tabs and closes them, with no WezTerm prompt.
    remember()
    leaving = true
    for _, each in ipairs(wezterm.mux.all_windows()) do
      local gui = each:gui_window()
      for _ = 1, gui and #each:tabs() or 0 do
        gui:perform_action(act.CloseCurrentTab { confirm = false }, gui:active_pane())
      end
    end
  elseif what == 'next' or what == 'previous' then
    window:perform_action(act.ActivateTabRelative(what == 'next' and 1 or -1), pane)
  elseif tabs[what] and unix then
    -- On the tab with this pane, or else the one in front, and a place to move it to.
    local id, place = value:match '^%a+ (%d+) ?(%d*) %d+$'
    local tab = id and tab_of(tonumber(id)) or window:active_tab()
    if tab then
      tabs[what](window, tab, tonumber(place))
    end
  elseif what == 'fullscreen' then
    -- Whatever Alt+Enter does in base.lua: fills the screen, or makes the window small again.
    for _, key in ipairs(config.keys) do
      if key.key == 'Enter' and key.mods == 'ALT' then
        window:perform_action(key.action, pane)
      end
    end
  end
end)

-- Alt+arrows walk kalipso-cli's tabs and on into the panes beside it, as if theirs were more
-- tabs: across with ← and →, and up and down with ↑ and ↓, which kalipso-cli only takes between
-- the halves of its split Terminal pane.
local function is_kalipso(pane)
  return pane:get_user_vars().KALIPSO == '1' and pane:is_alt_screen_active()
end
local function walk(side)
  return wezterm.action_callback(function(window, pane)
    local tab = pane:tab()
    local beside = tab and tab:get_pane_direction(side)
    if is_kalipso(pane) then
      local edge = side == 'Left' and 'first' or 'last'
      if not (beside and pane:get_user_vars().KALIPSO_EDGE == edge) then
        -- Its next tab, or round to its first.
        return window:perform_action(act.SendKey { key = side .. 'Arrow', mods = 'ALT' }, pane)
      end
    end
    if beside then
      beside:activate()
      if is_kalipso(beside) then
        -- In at the end nearest: its first tab from the left, its last from the right.
        local key = side == 'Right' and 'Home' or 'End'
        window:perform_action(act.SendKey { key = key, mods = 'ALT' }, beside)
      end
    end
  end)
end
-- To the other half of kalipso-cli's split Terminal pane, from the half on the other side, and
-- else to the split above or below.
local function climb(side)
  local from = side == 'Up' and 'below' or 'above'
  return wezterm.action_callback(function(window, pane)
    if is_kalipso(pane) and pane:get_user_vars().KALIPSO_SPLIT == from then
      return window:perform_action(act.SendKey { key = side .. 'Arrow', mods = 'ALT' }, pane)
    end
    window:perform_action(act.ActivatePaneDirection(side), pane)
  end)
end
for _, key in ipairs(config.keys) do
  local side = key.mods == 'ALT' and key.key:match '^(%a+)Arrow$'
  if side == 'Left' or side == 'Right' then
    key.action = walk(side)
  elseif side then
    key.action = climb(side)
  elseif key.mods == 'ALT' and key.key == 'r' then
    key.action = rename
  end
end
-- Ctrl+Shift+C copies WezTerm's own selection, a Shift+drag over kalipso-cli or any drag in a
-- shell. With none it leaves the clipboard alone: WezTerm would copy an empty one over what
-- kalipso-cli copied when its drag ended.
table.insert(config.keys, {
  key = 'c',
  mods = 'CTRL|SHIFT',
  action = wezterm.action_callback(function(window, pane)
    if window:get_selection_text_for_pane(pane) ~= '' then
      window:perform_action(act.CopyTo 'Clipboard', pane)
    end
  end),
})
-- What the project's agents are doing, from KALIPSO_AGENTS, which counts its Terminal tabs that
-- wait on an answer, work, are done and failed: an icon for the rest, ✗, ● or ✓, then a chip
-- counting those that wait, ?2 for two. Returns them as format items, and their width.
local function agents(value)
  local blocked, working, done, failed = (value or ''):match '^(%d+) (%d+) (%d+) (%d+)$'
  if not blocked then
    return {}, 0
  end
  local items, width = {}, 0
  if tonumber(failed) > 0 then
    items = { { Foreground = { AnsiColor = 'Red' } }, { Text = '✗ ' } }
  elseif tonumber(working) > 0 then
    items = { { Text = '● ' } }
  elseif tonumber(done) > 0 then
    items = { { Foreground = { AnsiColor = 'Lime' } }, { Text = '✓ ' } }
  end
  if #items > 0 then
    width = 2
  end
  if tonumber(blocked) > 0 then
    local chip = ' ?' .. blocked .. ' '
    table.insert(items, { Background = { AnsiColor = 'Yellow' } })
    table.insert(items, { Foreground = { AnsiColor = 'Black' } })
    table.insert(items, { Attribute = { Intensity = 'Bold' } })
    table.insert(items, { Text = chip })
    width = width + #chip
  end
  return items, width
end

-- A tab with kalipso-cli in it is named after its project, which kalipso-cli makes its title,
-- even while a split beside it has the focus, and shows what its agents are doing. A name given
-- with Alt+R goes before the project's.
wezterm.on('format-tab-title', function(tab, _, _, _, _, max_width)
  for _, pane in ipairs(tab.panes) do
    if pane.user_vars.KALIPSO == '1' then
      local marks, width = agents(pane.user_vars.KALIPSO_AGENTS)
      local name = tab.tab_title ~= '' and tab.tab_title or pane.title
      local title = string.format(' %d: %s ', tab.tab_index + 1, name)
      table.insert(marks, 1, { Text = wezterm.truncate_right(title, math.max(max_width - width, 1)) })
      return marks
    end
  end
end)

if unix then
  -- A new Kalipso in a new tab, not a shell, by key or the tab bar's +. Ctrl+Tab and
  -- Ctrl+PgUp/PgDn switch between them.
  table.insert(config.keys, { key = 't', mods = 'CTRL|SHIFT', action = act.SpawnCommandInNewTab(welcome) })
  -- And the rest of the tabs' menu: the tab closed last again, a second one like this, and close
  -- it as its own program would, asking about unsaved files first. Alt+R renames it.
  -- In order: each callback's name is counted as it's made, and every reload must make the same.
  for _, key in ipairs { { 'r', 'reopen' }, { 'd', 'duplicate' }, { 'w', 'close' } } do
    local run = wezterm.action_callback(function(window)
      tabs[key[2]](window, window:active_tab())
    end)
    table.insert(config.keys, { key = key[1], mods = 'CTRL|SHIFT', action = run })
  end
  wezterm.on('new-tab-button-click', function(window, pane, button)
    if button == 'Left' then
      window:perform_action(act.SpawnCommandInNewTab(welcome), pane)
      return false
    end
  end)

  -- Started with no project, as from its icon, Kalipso reopens the tabs it had when it closed,
  -- each project in its folder, where kalipso-cli reopens the rest of its session. Those whose
  -- folder is gone are left out. Otherwise, or with nothing kept, it opens as asked.
  wezterm.on('gui-startup', function(cmd)
    local cwd = cmd and cmd.cwd
    local saved = {}
    local file = (not cwd or cwd == wezterm.home_dir or cwd == '/') and io.open(record)
    if file then
      local ok, windows = pcall(wezterm.json_parse, file:read 'a')
      file:close()
      saved = ok and type(windows) == 'table' and windows or {}
    end
    -- A project's second tab, as a duplicate, starts afresh again.
    local opened, roots = {}, {}
    for _, kept in ipairs(saved) do
      local window, first, active
      local restored = { active = 0, tabs = {} }
      for index, tab in ipairs(kept.tabs or {}) do
        local spawn = spawn_of(tab, tab.root and roots[tab.root])
        if spawn then
          local new, pane
          if window then
            new, pane = window:spawn_tab(spawn)
          else
            new, pane, window = wezterm.mux.spawn_window(spawn)
            opened[#opened + 1] = restored
          end
          roots[tab.root or ''] = true
          first = first or new
          if index - 1 == tonumber(kept.active) then
            active, restored.active = new, #restored.tabs
          end
          -- A new tab comes to the front: the one meant to be there stays, so the window doesn't
          -- flick through them as they open.
          (active or first):activate()
          tab.pane = pane:pane_id()
          starting[tab.pane] = tab.root ~= nil
          restored.tabs[#restored.tabs + 1] = tab
          -- Written as they open, with their new panes, for each kalipso-cli to find its tab
          -- and draw them from its first frame.
          write(opened)
        end
      end
    end
    if #opened == 0 then
      wezterm.mux.spawn_window(cmd or {})
    end
  end)
end

if wezterm.target_triple:find 'linux' then
  -- AltGr+←/→ switch project tabs too. WezTerm hides AltGr from bindings and programs, so
  -- AltGr+← comes as a plain ←, but its press can be bound: it readies ← and → for one switch,
  -- for a moment. Any other key goes on as usual, as AltGr+2's @ does. Where Right Alt is a
  -- plain Alt, as in US layouts, its ← comes with Alt and goes on to the Alt+← above.
  -- AltGr tapped, then 1…9 goes to that tab: held, AltGr turns the digits into | @ # and the
  -- like, which still type.
  -- ponytail: WezTerm never reports AltGr's release, so AltGr tapped alone and then ← within the
  -- timeout switches too.
  table.insert(config.keys, {
    key = 'phys:RightAlt',
    action = act.ActivateKeyTable {
      name = 'altgr',
      one_shot = true,
      until_unknown = true,
      replace_current = true, -- AltGr pressed twice readies one switch, not two.
      timeout_milliseconds = 1500,
    },
  })
  config.key_tables = config.key_tables or {}
  config.key_tables.altgr = {
    { key = 'LeftArrow', action = act.ActivateTabRelative(-1) },
    { key = 'RightArrow', action = act.ActivateTabRelative(1) },
  }
  for number = 1, 9 do
    table.insert(config.key_tables.altgr, { key = tostring(number), action = act.ActivateTab(number - 1) })
  end
end

if wezterm.target_triple:find 'windows' then
  config.default_prog = { 'powershell.exe', '-NoLogo' }
end
if not wezterm.target_triple:find 'linux' then
  config.window_decorations = 'RESIZE' -- Otherwise the window can't be resized.
end

return config
