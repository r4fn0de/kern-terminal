-- Jira Links & Kern Midnight: ticket links you can ⌘-click, a custom app icon,
-- and a deep-blue editor theme.

kern.themes.register("Kern Midnight", {
    dark = true,
    fg = "#d6ddf0",
    bg = "#101425",
    cursor = "#d6ddf0",
    selection = "#2a3a6e",
    ansi = {
        "#1b2040", "#f26d6d", "#5ad68b", "#f0c674",
        "#6d8ef2", "#c792ea", "#5ac8d6", "#d6ddf0",
        "#3a4170", "#ff8585", "#7aeaa5", "#ffd98a",
        "#8aa5ff", "#dba8f5", "#7adce8", "#ffffff",
    },
})

-- Apply once at setup so the theme is visible immediately; users can switch back
-- by removing `custom_theme` from their config or applying another theme.
kern.themes.apply("Kern Midnight")

-- A simple sparkle glyph on a deep blue badge, shown for panes running Jira-ish tools.
kern.icons.register_app_icon({
    id = "jira",
    match_commands = { "jira" },
    match_titles = { "jira" },
    svg_path = "M7 1 L8.6 5.4 L13 7 L8.6 8.6 L7 13 L5.4 8.6 L1 7 L5.4 5.4 Z",
    color = "#ffffff",
    bg = "#2a3a9e",
})

-- Link matchers use Rust regex syntax — inside a Lua string the backslash must be
-- escaped, which is why the pattern below is 'PROJ-\\d+'.
kern.links.register_matcher({
    id = "jira-ticket",
    pattern = "PROJ-\\d+",
    on_click = function(e)
        local base = kern.config.get("base_url", "https://example.atlassian.net/browse/")
        local url = base .. e.text
        -- Opening a browser is a process, so this plugin declares process.exec.
        kern.process.exec("open", { url }, nil, function(result)
            if not result.ok then
                kern.ui.toast("could not open " .. url)
            end
        end)
        kern.log.info("opening " .. url)
    end,
})

kern.commands.register({
    id = "jira.apply-theme",
    title = "Apply Kern Midnight Theme",
    category = "Jira",
    run = function()
        kern.themes.apply("Kern Midnight")
        kern.ui.toast("Kern Midnight applied")
    end,
})

kern.log.info("jira-links-and-theme ready")
