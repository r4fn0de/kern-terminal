-- Agent Console: one place for the CLI coding agents running in Kern.
--
-- Pi, OMP, Codex and Claude Code report through OSC 7501, so the console never
-- scrapes the screen: it reads each pane's live activity and program status,
-- keeps an attention badge in the header, and opens a chat with the agent.
--
-- When the agent speaks ACP (Agent Client Protocol, JSON-RPC over stdio) the
-- chat is a native full-frame GUI: the plugin runs the agent itself, streams
-- its messages and tool calls, and sends prompts over the protocol. Agents
-- without an ACP entry get a docked chat over the terminal instead: the
-- transcript follows their status, and messages are typed into the pane.
--
-- "Agent Console" (cmd+alt+a) lists the running agents; picking one opens its
-- chat. Escape closes the chat and ends the ACP session it started.

local SUPPORTED = "Pi, OMP, Codex and Claude Code"

-- Match order matters: OMP first, because "oh-my-pi" also reads as Pi.
local AGENTS = {
    { name = "OMP", app = { "omp", "oh-my-pi" }, title = { "oh-my-pi", "omp" } },
    { name = "Pi", app = { "pi", "pi-tui", "pi-coding-agent" }, title = {} },
    { name = "Claude Code", app = { "claude", "claude-code" }, title = { "claude" } },
    { name = "Codex", app = { "codex" }, title = { "codex" } },
}

-- The ACP entry of each agent, when it has one: the native chat is used only
-- then, and the terminal chat is the fallback.
local ACP = {
    ["OMP"] = { "omp", "acp" },
    ["Codex"] = { "codex-acp" },
    ["Claude Code"] = { "claude-code-acp" },
    ["Pi"] = { "pi", "acp" },
}

local BADGE = "agent-console"
local DISMISS = "Dismiss all notifications"
local ATTENTION = { done = true, blocked = true, error = true, paused = true }

local agents = {} -- pane -> { app, activity, progress, heuristic, state, title, waiting }
local order = {} -- panes in the order they were first seen
local chats = {} -- pane -> transcript entries
local chat_pane = nil -- the pane whose chat is open
local acp = nil -- the running ACP chat, when the agent speaks the protocol

local open_console, open_chat, open_chat_only_agent

-- Event payload fields may arrive as JSON null (a userdata), never nil.
local function str(value)
    if type(value) == "string" then
        return value
    end
    return ""
end

local function words(text)
    local set = {}
    for word in str(text):lower():gmatch("[%w%-_%.]+") do
        set[word] = true
    end
    return set
end

-- The first meaningful token of a free-text title, read the way Kern's own icon
-- detection reads titles: only the leading word counts, never a path later in it.
local function leading_word(title)
    local trimmed = str(title):gsub("^[%s✳●◉▶›❯➜*]+", "")
    return trimmed:match("^[%w%-_%.]+")
end

local function identify(app, title)
    local app_words = words(app)
    for _, agent in ipairs(AGENTS) do
        for _, alias in ipairs(agent.app) do
            if app_words[alias] then
                return agent.name
            end
        end
    end
    -- Pi signs its title with its letter ("π - project") instead of a word.
    if str(title):find("π", 1, true) then
        return "Pi"
    end
    local first = leading_word(title)
    if first then
        for _, agent in ipairs(AGENTS) do
            for _, alias in ipairs(agent.title) do
                if first:lower() == alias then
                    return agent.name
                end
            end
        end
    end
    return nil
end

local function touch(pane)
    if agents[pane] then
        return
    end
    order[#order + 1] = pane
    agents[pane] = {
        app = "Agent",
        activity = nil,
        progress = nil,
        heuristic = false,
        state = "",
        title = "",
        waiting = false,
    }
end

-- Folds the pane's live activity and OSC 7501 status into its entry.
local function read_status(pane)
    local entry = agents[pane]
    if not entry then
        return
    end
    local activity = kern.panes.activity(pane)
    if activity then
        entry.activity = str(activity.state)
        entry.progress = activity.progress
        entry.heuristic = activity.heuristic == true
        entry.waiting = ATTENTION[entry.activity] == true
    end
    local program = kern.panes.program_status(pane)
    if program then
        entry.state = str(program.state)
        entry.title = str(program.title) ~= "" and str(program.title) or entry.title
        local name = identify(program.app, program.title)
        if name then
            entry.app = name
        end
    end
end

local function label(entry)
    if entry.activity then
        local text = entry.activity:gsub("^%l", string.upper)
        if entry.progress then
            text = text .. " " .. entry.progress .. "%"
        end
        if entry.heuristic then
            text = text .. " (inferred)"
        end
        return text
    end
    if entry.state ~= "" then
        return entry.state
    end
    return "Active"
end

local function refresh_badge()
    local waiting = 0
    for _, entry in pairs(agents) do
        if entry.waiting then
            waiting = waiting + 1
        end
    end
    if waiting == 0 then
        kern.ui.remove_header_badge(BADGE)
        return
    end
    kern.ui.set_header_badge(BADGE, {
        text = waiting .. (waiting == 1 and " agent" or " agents"),
        tone = "warning",
        tooltip = "Coding agents waiting - click for the Agent Console",
        on_click = function()
            open_chat_only_agent()
        end,
    })
end

-- ---------------------------------------------------------------- transcripts --

-- A transcript entry in a pane's chat; the panel shows the open pane's lines.
local function add(pane, entry)
    local lines = chats[pane]
    if not lines then
        return
    end
    local last = lines[#lines]
    if last then
        last.streaming = nil
    end
    lines[#lines + 1] = entry
    if chat_pane == pane then
        kern.ui.update_panel({ lines = lines })
    end
end

-- Merges a streamed chunk into the last line when it continues the same one.
local function stream(pane, text, role)
    if text == "" then
        return
    end
    local lines = chats[pane]
    if not lines then
        return
    end
    local last = lines[#lines]
    if last and last.streaming and last.role == role then
        last.text = last.text .. text
    else
        if last then
            last.streaming = false
        end
        lines[#lines + 1] = { text = text, role = role, streaming = true }
    end
    if chat_pane == pane then
        kern.ui.update_panel({ lines = lines })
    end
end

-- Reasoning collapses like OpenCode's: one live "Thinking…" row that settles
-- into a "Thought: <summary>" note instead of flooding the transcript.
local function think(text)
    if text == "" or not acp then
        return
    end
    acp.thought_text = acp.thought_text .. text
    local lines = chats[chat_pane]
    if not lines then
        return
    end
    if not acp.thought_line then
        lines[#lines + 1] = { text = "Thinking…", role = "note", streaming = true }
        acp.thought_line = #lines
    end
    kern.ui.update_panel({ lines = lines })
end

local function settle_thought()
    if not acp or not acp.thought_line then
        return
    end
    local lines = chats[chat_pane]
    local line = lines and lines[acp.thought_line]
    if line then
        local summary = acp.thought_text:gsub("%s+", " ")
        if #summary > 72 then
            summary = summary:sub(1, 72) .. "…"
        end
        line.text = summary ~= "" and ("Thought: " .. summary) or "Thought"
        line.streaming = false
    end
    acp.thought_line = nil
    acp.thought_text = ""
    if lines then
        kern.ui.update_panel({ lines = lines })
    end
end

-- ------------------------------------------------------------------ ACP chat --

local function acp_send(message)
    if not acp or not acp.handle then
        return false
    end
    local ok = kern.process.write(acp.handle, kern.json.encode(message) .. "\n")
    return ok == true
end

local function acp_request(method, params)
    acp.next_id = acp.next_id + 1
    local id = acp.next_id
    acp.pending[id] = method
    acp_send({ jsonrpc = "2.0", id = id, method = method, params = params })
    return id
end

local function error_text(error)
    if type(error) ~= "table" then
        return "unknown error"
    end
    local text = tostring(error.message or error.code or "unknown error")
    local details = type(error.data) == "table" and error.data.details
    if type(details) == "string" and details ~= "" then
        text = text .. " (" .. details .. ")"
    end
    return text
end

local function handle_update(update)
    if type(update) ~= "table" or not chat_pane then
        return
    end
    local kind = update.sessionUpdate
    if kind == "agent_message_chunk" then
        settle_thought()
        stream(chat_pane, str(update.content and update.content.text), "agent")
    elseif kind == "agent_thought_chunk" then
        think(str(update.content and update.content.text))
    elseif kind == "tool_call" then
        settle_thought()
        add(chat_pane, {
            text = str(update.title) ~= "" and update.title or (str(update.kind) ~= "" and update.kind or "Tool call"),
            role = "status",
            tone = "info",
            badge = "Running",
        })
    elseif kind == "tool_call_update" then
        local failed = update.status == "failed"
        add(chat_pane, {
            text = str(update.title) ~= "" and update.title or "Tool call",
            role = "status",
            tone = failed and "danger" or "success",
            badge = failed and "Failed" or "Done",
        })
    elseif kind == "plan" then
        add(chat_pane, { text = "Plan updated", role = "status", tone = "neutral", badge = "Plan" })
    elseif kind == "current_mode_update" then
        add(chat_pane, {
            text = "Mode: " .. tostring(update.currentModeId),
            role = "status",
            tone = "neutral",
            badge = "Mode",
        })
    end
end

-- A GUI never approves a tool on its own: without an explicit user answer the
-- first reject option is taken, and `auto_approve` in plugins.toml opts in.
local function answer_permission(message)
    local params = message.params or {}
    local options = params.options or {}
    local auto = kern.config.get("auto_approve", false) == true
    local chosen = nil
    local wanted = auto and { "allow_once", "allow_always" } or { "reject_once", "reject_always" }
    for _, kind in ipairs(wanted) do
        for _, option in ipairs(options) do
            if option.kind == kind then
                chosen = option
                break
            end
        end
        if chosen then
            break
        end
    end
    local title = (params.toolCall and params.toolCall.title) or "Tool call"
    add(chat_pane, {
        text = title,
        role = "status",
        tone = chosen and chosen.kind:find("^allow") and "success" or "warning",
        badge = chosen and chosen.name or "No options",
    })
    local result = { outcome = { outcome = "cancelled" } }
    if chosen then
        result = { outcome = { outcome = "selected", optionId = chosen.optionId } }
    end
    acp_send({ jsonrpc = "2.0", id = message.id, result = result })
end

local function on_acp_line(e)
    if not acp or e.stream ~= "stdout" then
        return
    end
    local ok, message = pcall(kern.json.decode, e.line)
    if not ok or type(message) ~= "table" then
        add(chat_pane, { text = e.line, role = "note" })
        return
    end
    if message.id ~= nil and (message.result ~= nil or message.error ~= nil) then
        local method = acp.pending[message.id]
        acp.pending[message.id] = nil
        if method == "initialize" then
            if message.result then
                local info = message.result.agentInfo or {}
                acp.agent = str(info.name) ~= "" and info.name or acp.app
                if str(info.version) ~= "" then
                    acp.agent = acp.agent .. " " .. info.version
                end
                acp_request("session/new", {
                    cwd = acp.cwd,
                    mcpServers = kern.json.array({}),
                })
            else
                add(chat_pane, {
                    text = "The agent could not start: " .. error_text(message.error),
                    role = "status",
                    tone = "danger",
                    badge = "Error",
                })
            end
        elseif method == "session/new" then
            local result = message.result or {}
            if result.sessionId then
                acp.session = result.sessionId
                add(chat_pane, {
                    text = "Connected to " .. acp.agent,
                    role = "status",
                    tone = "success",
                    badge = "Ready",
                })
            else
                add(chat_pane, {
                    text = "The agent opened no session: " .. error_text(message.error),
                    role = "status",
                    tone = "danger",
                    badge = "Error",
                })
            end
        elseif method == "session/prompt" then
            acp.busy = false
            settle_thought()
            local lines = chats[chat_pane]
            local last = lines and lines[#lines]
            if last then
                last.streaming = false
            end
            if lines then
                kern.ui.update_panel({ lines = lines })
            end
            if message.error then
                add(chat_pane, {
                    text = "The turn failed: " .. error_text(message.error),
                    role = "status",
                    tone = "danger",
                    badge = "Error",
                })
            elseif message.result and message.result.stopReason ~= "end_turn" then
                add(chat_pane, {
                    text = "Turn ended: " .. tostring(message.result.stopReason),
                    role = "status",
                    tone = "neutral",
                    badge = "Stopped",
                })
            end
        end
        return
    end
    local method = message.method
    if method == "session/update" then
        handle_update(message.params and message.params.update)
    elseif method == "session/request_permission" then
        answer_permission(message)
    elseif message.id ~= nil then
        -- An agent request this chat cannot serve is refused, never left hanging.
        acp_send({
            jsonrpc = "2.0",
            id = message.id,
            error = { code = -32601, message = "not supported" },
        })
    end
end

local function on_acp_exit(e)
    if acp then
        acp.handle = nil
        add(chat_pane, {
            text = "The agent exited (" .. tostring(e.code) .. ")",
            role = "status",
            tone = "warning",
            badge = "Exited",
        })
    end
end

local function submit_acp(e)
    local text = str(e.text):gsub("%s+$", "")
    if text == "" or not acp then
        return
    end
    if not acp.session then
        kern.ui.toast("The chat is still connecting…")
        return
    end
    if acp.busy then
        kern.ui.toast("The agent is still working")
        return
    end
    acp.busy = true
    add(chat_pane, { text = text, role = "user" })
    acp_request("session/prompt", {
        sessionId = acp.session,
        prompt = { { type = "text", text = text } },
    })
end

local function close_acp()
    if acp and acp.handle then
        kern.process.kill(acp.handle)
    end
    acp = nil
    chat_pane = nil
end

-- Opens the native ACP chat when the agent can be spawned; false falls back to
-- the terminal chat.
local function start_acp(pane, entry)
    local command = ACP[entry.app]
    if not command then
        return false
    end
    local cwd = kern.panes.cwd(pane)
    if not cwd or cwd == "" then
        -- ACP needs an absolute working directory; without one the terminal
        -- chat is the honest fallback.
        return false
    end
    acp = {
        app = entry.app,
        handle = nil,
        next_id = 0,
        pending = {},
        session = nil,
        busy = false,
        agent = entry.app,
        cwd = cwd,
        thought_line = nil,
        thought_text = "",
    }
    chats[pane] = {
        { text = string.format("%s · pane %d · ACP", entry.app, pane), role = "note" },
    }
    local args = {}
    for index = 2, #command do
        args[#args + 1] = command[index]
    end
    local handle, err = kern.process.spawn(command[1], args, {
        cwd = cwd ~= "" and cwd or nil,
    }, {
        on_line = on_acp_line,
        on_exit = on_acp_exit,
    })
    if not handle then
        acp = nil
        chats[pane] = nil
        return false
    end
    acp.handle = handle
    chat_pane = pane
    kern.ui.open_panel({
        id = "agent-chat",
        title = string.format("%s · pane %d", entry.app, pane),
        mode = "frame",
        lines = chats[pane],
        placeholder = "Ask " .. entry.app .. ", Enter sends…",
        hint = string.format("%s · %s · Enter sends · Esc closes", entry.app, cwd),
        on_submit = submit_acp,
        on_close = close_acp,
    })
    acp_request("initialize", {
        protocolVersion = 1,
        clientCapabilities = {
            fs = { readTextFile = false, writeTextFile = false },
            terminal = false,
        },
        clientInfo = { name = "kern-agent-console", version = "1.0.0" },
    })
    return true
end

-- ----------------------------------------------------------- terminal chat --

local function open_terminal_chat(pane, entry, passive)
    chat_pane = pane
    local lines = chats[pane]
    if not lines then
        lines = {
            { text = string.format("%s · pane %d", entry.app, pane), role = "note" },
            {
                text = entry.title ~= "" and entry.title or "agent running",
                role = "status",
                tone = "info",
                badge = label(entry),
            },
        }
        chats[pane] = lines
    end
    kern.ui.open_panel({
        id = "agent-chat",
        title = string.format("%s · pane %d", entry.app, pane),
        lines = lines,
        passive = passive == true,
        placeholder = "Ask " .. entry.app .. ", Enter sends…",
        hint = "Enter sends · Esc closes the chat",
        on_submit = function(e)
            local text = str(e.text):gsub("%s+$", "")
            if text == "" then
                return
            end
            local ok, err = kern.panes.send_text(pane, text .. "\n")
            if not ok then
                add(pane, { text = "could not send: " .. tostring(err), role = "note" })
                return
            end
            entry.waiting = false
            refresh_badge()
            add(pane, { text = text, role = "user" })
        end,
        on_close = function()
            chat_pane = nil
        end,
    })
end

open_chat = function(pane, auto)
    local entry = agents[pane]
    if not entry then
        return
    end
    if start_acp(pane, entry) then
        return
    end
    open_terminal_chat(pane, entry, auto)
end

open_chat_only_agent = function()
    local live = {}
    for _, pane in ipairs(kern.panes.list()) do
        live[pane.id] = true
    end
    local only = nil
    for _, pane in ipairs(order) do
        if agents[pane] and live[pane] then
            if only then
                open_console()
                return
            end
            only = pane
        end
    end
    if only then
        open_chat(only)
    else
        open_console()
    end
end

kern.events.on("program_status", function(e)
    local name = identify(e.app, e.title)
    if not name then
        return
    end
    touch(e.pane)
    local entry = agents[e.pane]
    entry.app = name
    entry.state = str(e.state)
    if str(e.title) ~= "" then
        entry.title = str(e.title)
    end
    entry.waiting = entry.state:lower() ~= "working" and entry.state:lower() ~= "idle"
    read_status(e.pane)
    refresh_badge()
    if chats[e.pane] and chat_pane == e.pane and not acp then
        add(e.pane, {
            text = entry.title ~= "" and entry.title or "status changed",
            role = "status",
            tone = entry.waiting and "warning" or "info",
            badge = label(entry),
        })
    end
end)

kern.events.on("title_change", function(e)
    local entry = agents[e.pane]
    if entry and type(e.title) == "string" then
        entry.title = e.title
    end
end)

-- Running an agent opens its chat on the spot, the way Tern offers its native
-- chat: the GUI is the agent's front end. `auto_open = false` in plugins.toml
-- keeps the agent's own interface.
kern.events.on("command_start", function(e)
    local name = identify(str(e.command), nil)
    if not name or type(e.pane) ~= "number" or e.tab ~= kern.tabs.active() then
        return
    end
    if kern.config.get("auto_open", true) ~= true or chat_pane ~= nil then
        return
    end
    touch(e.pane)
    agents[e.pane].app = name
    read_status(e.pane)
    open_chat(e.pane, true)
end)

open_console = function()
    -- Every live pane first: an agent that is working (and so never fires an
    -- attention event) is still listed by its reported identity or its title.
    for _, pane in ipairs(kern.panes.list()) do
        local name = identify(nil, pane.title)
        local program = kern.panes.program_status(pane.id)
        if name or program then
            touch(pane.id)
            if name then
                agents[pane.id].app = name
            end
            if str(pane.title) ~= "" then
                agents[pane.id].title = pane.title
            end
            read_status(pane.id)
        end
    end
    local live = {}
    for _, pane in ipairs(kern.panes.list()) do
        live[pane.id] = true
    end
    local items = {}
    local by_item = {}
    for _, pane in ipairs(order) do
        local entry = agents[pane]
        if entry and live[pane] then
            local item = string.format("%s · %s · pane %d", entry.app, label(entry), pane)
            items[#items + 1] = item
            by_item[item] = pane
        end
    end
    if #items == 0 then
        kern.ui.open_modal({
            id = "agent-console",
            kind = "markdown",
            title = "Agent Console",
            body = "No coding agent is running.\n\nSupported: "
                .. SUPPORTED
                .. ". Start one in a pane and it appears here.",
        })
        return
    end
    items[#items + 1] = DISMISS
    kern.ui.open_modal({
        id = "agent-console",
        kind = "list",
        title = "Agent Console",
        placeholder = "Filter agents…",
        items = items,
        on_select = function(e)
            local item = str(e.item)
            if item == DISMISS then
                for _, entry in pairs(agents) do
                    entry.waiting = false
                end
                refresh_badge()
                return
            end
            local pane = by_item[item]
            if pane then
                open_chat(pane)
            end
        end,
    })
end

kern.commands.register({
    id = "agent-console.open",
    title = "Agent Console",
    description = "Status and prompts for " .. SUPPORTED,
    category = "Agents",
    shortcut = "cmd+alt+a",
    run = function()
        open_console()
    end,
})
kern.keymaps.bind("cmd+alt+a", "agent-console.open")

kern.log.info("agent-console ready")
