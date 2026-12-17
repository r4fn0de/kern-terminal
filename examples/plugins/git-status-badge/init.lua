-- Git Status Badge: watches where your shell is and mirrors the branch into the header.
--
-- cwd_change events carry the pane's working directory, so the badge follows you across
-- projects; clicking the badge refreshes it on demand.

local badge_id = "git-status"
local cwd_by_pane = {}
local pending = false

local function show(text, tone, tooltip)
    kern.ui.set_header_badge(badge_id, {
        text = text,
        tone = tone,
        tooltip = tooltip or "Git status",
        on_click = function()
            -- Clicking re-runs the detection for the active pane.
            local pane = kern.panes.active() or 0
            refresh(pane)
        end,
    })
end

local function hide()
    kern.ui.remove_header_badge(badge_id)
end

local function parse_status(branch_out, status_out)
    local branch = branch_out.stdout:gsub("%s+", "")
    if branch == "" or branch == "HEAD" then
        branch = "detached"
    end
    local dirty = status_out.stdout ~= nil and status_out.stdout:gsub("%s+", "") ~= ""
    return branch, dirty
end

function refresh(pane)
    local cwd = cwd_by_pane[pane]
    if cwd == nil or pending then
        if cwd == nil then
            hide()
        end
        return
    end
    pending = true
    kern.process.exec("git", { "rev-parse", "--abbrev-ref", "HEAD" }, { cwd = cwd }, function(branch_result)
        if not branch_result.ok then
            pending = false
            hide()
            return
        end
        kern.process.exec("git", { "status", "--porcelain" }, { cwd = cwd }, function(status_result)
            pending = false
            if not status_result.ok then
                hide()
                return
            end
            local branch, dirty = parse_status(branch_result, status_result)
            local text = branch .. (dirty and " ●" or "")
            show(text, dirty and "warning" or "success", cwd)
        end)
    end)
end

kern.events.on("cwd_change", function(e)
    cwd_by_pane[e.pane] = e.cwd
    refresh(e.pane)
end)

kern.events.on("prompt_start", function(e)
    -- A fresh prompt is when the branch is most likely to have changed.
    refresh(e.pane)
end)

kern.commands.register({
    id = "git-badge.refresh",
    title = "Refresh Git Badge",
    category = "Git",
    run = function()
        refresh(kern.panes.active() or 0)
    end,
})

kern.log.info("git-status-badge ready")
