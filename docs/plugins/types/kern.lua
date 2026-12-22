---@meta

--- kern plugin API type definitions for the Lua Language Server.
--- Point workspace.library at this directory; see docs/plugins/README.md.

---@class kern
---@field version string host version
---@field dark boolean current appearance (true = dark)
---@field commands kern.commands
---@field keymaps kern.keymaps
---@field tabs kern.tabs
---@field panes kern.panes
---@field events kern.events
---@field ui kern.ui
---@field themes kern.themes
---@field icons kern.icons
---@field links kern.links
---@field clipboard kern.clipboard
---@field storage kern.storage
---@field config kern.config
---@field timers kern.timers
---@field process kern.process
---@field http kern.http
---@field json kern.json
---@field log kern.log
kern = {}

-- ---------------------------------------------------------------- commands --

---@class CommandSpec
---@field id string unique command id, e.g. "my.cmd"
---@field title? string palette title
---@field description? string palette tooltip
---@field category? string grouping label
---@field shortcut? string display shortcut, e.g. "cmd+shift+g"
---@field run fun(args?: any) command body

---@class kern.commands
kern.commands = {}

---@param spec CommandSpec
---@return boolean? ok
---@return string? err "permission denied: commands"
function kern.commands.register(spec) end

---@param id string
function kern.commands.unregister(id) end

---@param id string
---@param args? any
function kern.commands.run(id, args) end

-- ---------------------------------------------------------------- keymaps --

---@class kern.keymaps
kern.keymaps = {}

---Bind a chord like "cmd+shift+g", "alt+j" or "ctrl+k" to a command id or function.
---@param chord string
---@param target string|fun()
---@return boolean? ok
---@return string? err invalid chord or permission error
function kern.keymaps.bind(chord, target) end

---@param chord string
function kern.keymaps.unbind(chord) end

-- ------------------------------------------------------------------ tabs --

---@class TabInfo
---@field id integer
---@field title string
---@field pinned boolean
---@field active boolean

---@class kern.tabs
kern.tabs = {}

---@return TabInfo[]
function kern.tabs.list() end

---@return integer
function kern.tabs.active() end

---@return boolean? ok
---@return string? err
function kern.tabs.new() end

---@param tab integer
---@return boolean? ok
---@return string? err
function kern.tabs.focus(tab) end

---@param tab integer
---@param name string
---@return boolean? ok
---@return string? err
function kern.tabs.rename(tab, name) end

---@param tab integer
---@param pinned boolean
---@return boolean? ok
---@return string? err
function kern.tabs.pin(tab, pinned) end

---@param tab integer
---@return boolean? ok
---@return string? err
function kern.tabs.close(tab) end

-- ----------------------------------------------------------------- panes --

---@class PaneInfo
---@field id integer
---@field tab integer
---@field title string
---@field active boolean

---@class kern.panes
kern.panes = {}

---@return integer?
function kern.panes.active() end

---@return PaneInfo[]
function kern.panes.list() end

---@return boolean? ok
---@return string? err
function kern.panes.split() end

---@param pane integer
---@return boolean? ok
---@return string? err
function kern.panes.close(pane) end

---Write raw bytes to the pane's PTY. Requires pty.write.
---@param pane integer
---@param text string include "\n" to execute
---@return boolean? ok
---@return string? err "permission denied: pty.write"
function kern.panes.send_text(pane, text) end

---Paste via the bracketed-paste path. Requires pty.write.
---@param pane integer
---@param text string
---@return boolean? ok
---@return string? err
function kern.panes.paste(pane, text) end

---@param pane integer
---@return string? screen visible screen text (requires pty.read)
---@return string? err "permission denied: pty.read"
function kern.panes.screen_text(pane) end

---@param pane integer
---@return string? selection current selection (requires pty.read)
---@return string? err
function kern.panes.selection(pane) end

---@param pane integer
---@return string? cwd working directory (requires pty.read)
---@return string? err
function kern.panes.cwd(pane) end

---@class PaneActivity
---@field state "working"|"done"|"blocked"|"error"|"paused"|"idle"
---@field progress? integer 0-100 when the program reported one
---@field heuristic boolean true when the state is inferred from output recency

---The live activity signal the tab chrome shows: explicit OSC 7501 / 9;4 first,
---then the agent recency fallback.
---@param pane integer
---@return PaneActivity? activity nil for an idle pane with nothing to report
function kern.panes.activity(pane) end

---@class PaneProgram
---@field state string "Working", "Done", "Waiting for answer", …
---@field app? string the program identity it reported
---@field title? string
---@field msg? string

---The pane's highest-priority OSC 7501 program status, when it reports one.
---@param pane integer
---@return PaneProgram? program
function kern.panes.program_status(pane) end

-- ---------------------------------------------------------------- events --

---@class OutputEvent { pane: integer, tab: integer, text: string }
---@class TitleChangeEvent { pane: integer, tab: integer, title: string }
---@class CwdChangeEvent { pane: integer, tab: integer, cwd: string }
---@class PaneTabEvent { pane: integer, tab: integer }
---@class TabEvent { id: integer }
---@class ProgramStatusEvent { pane: integer, tab: integer, state: string, title: string, app: string, msg: string }
---@class OscCustomEvent { pane: integer, tab: integer, code: string, body: string }
---@class ThemeChangeEvent { dark: boolean }
---@class CommandStartEvent { pane: integer, tab: integer, command: string, cwd: string? }

---@alias kern.EventName
---| "output"          # OutputEvent
---| "title_change"    # TitleChangeEvent
---| "cwd_change"      # CwdChangeEvent
---| "bell"            # PaneTabEvent
---| "prompt_start"    # PaneTabEvent
---| "command_start"   # CommandStartEvent
---| "tab_open"        # TabEvent
---| "tab_close"       # TabEvent
---| "pane_focus"      # PaneTabEvent
---| "program_status"  # ProgramStatusEvent
---| "osc_custom"      # OscCustomEvent
---| "theme_change"    # ThemeChangeEvent

---@class kern.events
kern.events = {}

---@param event kern.EventName
---@param fn fun(e: table)
---@return integer? sub_id subscription id for events.off
---@return string? err "permission denied: events"
function kern.events.on(event, fn) end

---@param sub_id integer
function kern.events.off(sub_id) end

-- -------------------------------------------------------------------- ui --

---@alias BadgeTone "neutral"|"info"|"success"|"warning"|"danger"

---@class BadgeSpec
---@field text? string
---@field tone? BadgeTone
---@field tooltip? string
---@field on_click? fun() header badges only; makes the pill clickable

---@class StatusSpec
---@field text? string
---@field tone? BadgeTone
---@field tooltip? string
---@field align? "left"|"right"
---@field on_click? fun()

---@class ModalSelectEvent
---@field item? string picked item, nil when dismissed

---@class ModalSubmitEvent
---@field text? string input contents

---@class ModalSpec
---@field id? string
---@field title? string
---@field kind? "list"|"input"|"markdown"|"confirm" default "list"
---@field items? string[] list items
---@field placeholder? string filter/input placeholder
---@field body? string prompt or markdown body
---@field confirm_label? string default "OK"
---@field cancel_label? string default "Cancel"
---@field on_submit? fun(e: ModalSubmitEvent?) input/confirm callback
---@field on_select? fun(e: ModalSelectEvent) list callback
---@field on_cancel? fun() any dismissal

---@class PanelLine
---@field text string
---@field role? "agent"|"user"|"status"|"note" default "agent"
---@field tone? BadgeTone pill color for status entries
---@field badge? string pill text for status entries; empty hides it
---@field streaming? boolean live entry, drawn with a trailing caret

---@class PanelSpec
---@field id? string
---@field title? string
---@field mode? "dock"|"frame" default "dock"; frame fills the content area
---@field passive? boolean never take keys until the input row is clicked
---@field lines? (string|PanelLine)[] transcript, oldest first; the view follows the newest
---@field placeholder? string shows the input row with this hint; omit for read-only
---@field hint? string small hint under the input row
---@field input? string initial input text
---@field on_submit? fun(e: ModalSubmitEvent) input callback; the input clears, the panel stays
---@field on_close? fun() Escape or the close button

---@class kern.ui
kern.ui = {}

---@param msg string
---@return boolean? ok
---@return string? err
function kern.ui.toast(msg) end

---System notification. Requires notifications.
---@param title string
---@param body string
---@return boolean? ok
---@return string? err
function kern.ui.notify(title, body) end

---@param id string
---@param spec BadgeSpec
---@return boolean? ok
---@return string? err
function kern.ui.set_header_badge(id, spec) end

---@param id string
function kern.ui.remove_header_badge(id) end

---@param tab integer
---@param id string
---@param spec BadgeSpec
---@return boolean? ok
---@return string? err
function kern.ui.set_sidebar_badge(tab, id, spec) end

---@param tab integer
---@param id string
function kern.ui.clear_sidebar_badge(tab, id) end

---@param spec ModalSpec
---@return boolean? ok
---@return string? err
function kern.ui.open_modal(spec) end

function kern.ui.close_modal() end

---@param spec PanelSpec
---@return boolean? ok
---@return string? err
function kern.ui.open_panel(spec) end

---@param patch { title?: string, lines?: (string|PanelLine)[], append?: (string|PanelLine)[] }
---@return boolean? ok
---@return string? err
function kern.ui.update_panel(patch) end

function kern.ui.close_panel() end

---@return boolean? ok
---@return string? err
function kern.ui.open_palette() end

-- ---------------------------------------------------------------- themes --

---@class ThemeSpec
---@field dark? boolean default true
---@field fg? string "#rrggbb"
---@field bg? string "#rrggbb"
---@field cursor? string "#rrggbb"
---@field selection? string "#rrggbb"
---@field ansi? string[] exactly 16 "#rrggbb" colors

---@class kern.themes
kern.themes = {}

---@param name string
---@param palette ThemeSpec
---@return boolean? ok
---@return string? err
function kern.themes.register(name, palette) end

---@param name string
---@return boolean? ok
---@return string? err
function kern.themes.apply(name) end

---@return string?
function kern.themes.current() end

-- ----------------------------------------------------------------- icons --

---@class AppIconSpec
---@field id? string
---@field match_commands? string[] foreground command substrings
---@field match_titles? string[] pane title substrings
---@field svg_path? string SVG path data in a 14x14 viewbox
---@field color? string glyph "#rrggbb"
---@field bg? string badge background "#rrggbb"

---@class kern.icons
kern.icons = {}

---@param spec AppIconSpec
---@return boolean? ok
---@return string? err
function kern.icons.register_app_icon(spec) end

-- ----------------------------------------------------------------- links --

---@class LinkClickEvent
---@field text string the matched text

---@class LinkMatcherSpec
---@field id? string
---@field pattern string Rust regex; escape backslashes in Lua: 'PROJ-\\d+'
---@field on_click? fun(e: LinkClickEvent)

---@class kern.links
kern.links = {}

---@param spec LinkMatcherSpec
---@return boolean? ok
---@return string? err "invalid regex: …" or permission error
function kern.links.register_matcher(spec) end

-- ------------------------------------------------------------- clipboard --

---@class ClipboardEvent
---@field text? string

---@class kern.clipboard
kern.clipboard = {}

---@param text string
---@return boolean? ok
---@return string? err "permission denied: clipboard"
function kern.clipboard.write(text) end

---@param fn fun(e: ClipboardEvent)
---@return boolean? ok
---@return string? err
function kern.clipboard.read(fn) end

-- -------------------------------------------------------------- storage --

---@class kern.storage
kern.storage = {}

---@param key string
---@return any? value JSON-decoded value, or nil (requires storage)
---@return string? err
function kern.storage.get(key) end

---@param key string
---@param value any JSON-serializable value
---@return boolean? ok
---@return string? err
function kern.storage.set(key, value) end

---@param key string
---@return boolean? ok
---@return string? err
function kern.storage.delete(key) end

-- --------------------------------------------------------------- config --

---@class kern.config
kern.config = {}

---Read this plugin's own [plugins.<id>.config] values from plugins.toml.
---@param key string
---@param default? any
---@return any?
function kern.config.get(key, default) end

-- --------------------------------------------------------------- timers --

---@class kern.timers
kern.timers = {}

---@param ms integer milliseconds (minimum 1)
---@param fn fun()
---@return integer timer_id
function kern.timers.set_timeout(ms, fn) end

---@param ms integer milliseconds (minimum 10)
---@param fn fun()
---@return integer timer_id
function kern.timers.set_interval(ms, fn) end

---@param timer_id integer
function kern.timers.clear(timer_id) end

-- -------------------------------------------------------------- process --

---@class ExecOpts
---@field cwd? string working directory
---@field timeout_ms? integer default 15000, minimum 100

---@class ExecResult
---@field ok boolean exit status success
---@field stdout string
---@field stderr string
---@field code integer exit code, -1 when unknown/killed

---@class kern.process
kern.process = {}

---Runs off the UI thread; the callback fires on the main loop. Requires process.exec.
---@param cmd string
---@param args? string[]
---@param opts? ExecOpts
---@param callback fun(result: ExecResult)
---@return boolean? ok
---@return string? err "permission denied: process.exec"
function kern.process.exec(cmd, args, opts, callback) end

---@class SpawnCallbacks
---@field on_line? fun(e: { handle: integer, stream: "stdout"|"stderr", line: string })
---@field on_exit? fun(e: { handle: integer, code: integer }) runs after every line

---Starts a long-running child and keeps its stdin open. Requires process.exec.
---@param cmd string
---@param args? string[]
---@param opts? { cwd?: string }
---@param callbacks? SpawnCallbacks
---@return integer? handle
---@return string? err
function kern.process.spawn(cmd, args, opts, callbacks) end

---@param handle integer
---@param text string
---@return boolean? ok
---@return string? err
function kern.process.write(handle, text) end

---Closes the child's stdin so it sees EOF.
---@param handle integer
---@return boolean? ok
---@return string? err
function kern.process.close_stdin(handle) end

---@param handle integer
---@return boolean? ok
---@return string? err
function kern.process.kill(handle) end

-- ----------------------------------------------------------------- http --

---@class HttpRequest
---@field method? string default "GET"
---@field url string required
---@field headers? table<string, string>
---@field body? string
---@field timeout_ms? integer default 15000

---@class HttpResponse
---@field ok boolean true for 2xx/3xx
---@field status integer HTTP status, 0 on transport errors
---@field body string
---@field error string empty when ok

---@class kern.http
kern.http = {}

---Requires net.http.
---@param request HttpRequest
---@param callback fun(res: HttpResponse)
---@return boolean? ok
---@return string? err "permission denied: net.http"
function kern.http.request(request, callback) end

-- ------------------------------------------------------------------ json --

---@class kern.json
kern.json = {}

---@param value any
---@return string
function kern.json.encode(value) end

---Raises on invalid input; wrap in pcall for untrusted data.
---@param text string
---@return any
function kern.json.decode(text) end

---Marks a table as a JSON array, so an empty one encodes as [] and not {}.
---@param values? any[]
---@return any[]
function kern.json.array(values) end

-- ------------------------------------------------------------------- log --

---@class kern.log
kern.log = {}

---@param msg string
function kern.log.info(msg) end

---@param msg string
function kern.log.warn(msg) end

---@param msg string
function kern.log.error(msg) end
