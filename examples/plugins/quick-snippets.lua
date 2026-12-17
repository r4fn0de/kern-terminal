-- @kern-name: Quick Snippets
-- @kern-description: A palette of handy shell snippets, sent to the active pane.
-- @kern-version: 1.0.0
-- @kern-permissions: pty.write ui commands keybindings events
--
-- Single-file plugins live directly in ~/.config/kern/plugins/. Copy this file there
-- (or symlink it) and reload plugins from the Command Palette (⌘⇧P).

local snippets = {
    "git log --oneline --graph --all -20",
    "git status --short --branch",
    "ls -lah",
    "cd ..",
    "clear",
    "htop",
    "cargo test",
    "cargo clippy --all-targets -- -D warnings",
    "rg --files | head -50",
    "echo $PATH | tr ':' '\\n'",
}

local function pick_snippet()
    kern.ui.open_modal({
        id = "quick-snippets",
        title = "Quick Snippets",
        kind = "list",
        items = snippets,
        placeholder = "Filter snippets…",
        on_select = function(e)
            if e.item == nil then
                return
            end
            local pane = kern.panes.active() or 0
            kern.panes.send_text(pane, e.item .. "\n")
        end,
    })
end

kern.commands.register({
    id = "snippets.pick",
    title = "Insert Shell Snippet…",
    description = "Pick a shell snippet and send it to the active pane",
    category = "Snippets",
    run = pick_snippet,
})

-- ⌃G opens the snippet picker from anywhere.
kern.keymaps.bind("ctrl+g", "snippets.pick")

kern.log.info("quick-snippets ready with " .. #snippets .. " snippets")
