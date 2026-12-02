"""The inline icons of the Weavon website.

Each icon is a 24 by 24 outline with a 1.75 px stroke, round caps, and round
joins. The stroke uses `currentColor`, so an icon takes the color of its text.
"""

from __future__ import annotations

PATHS = {
    "terminal": '<rect x="3" y="4.5" width="18" height="15" rx="2.5"/><path d="M7 9.5l3 2.5-3 2.5M12.5 15H17"/>',
    "link": '<path d="M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1"/><path d="M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1"/>',
    "package": '<path d="M12 3l8 4.5v9L12 21l-8-4.5v-9L12 3z"/><path d="M4 7.5l8 4.5 8-4.5M12 12v9"/>',
    "container": '<rect x="3.5" y="12.5" width="7" height="7" rx="1.4"/><rect x="13.5" y="12.5" width="7" height="7" rx="1.4"/><rect x="8.5" y="4.5" width="7" height="7" rx="1.4"/>',
    "code": '<path d="M8.5 7.5L4 12l4.5 4.5M15.5 7.5L20 12l-4.5 4.5M13.5 5l-3 14"/>',
    "editor": '<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M3 8.5h18M7 12.5h5M7 15.5h8"/>',
    "workflow": '<circle cx="6" cy="6" r="2.5"/><circle cx="18" cy="18" r="2.5"/><path d="M8.5 6H14a4 4 0 0 1 4 4v5.5"/>',
    "commit": '<circle cx="12" cy="12" r="3.5"/><path d="M3 12h5.5M15.5 12H21"/>',
    "windows": '<rect x="3.5" y="3.5" width="7.5" height="7.5" rx="1.2"/><rect x="13" y="3.5" width="7.5" height="7.5" rx="1.2"/><rect x="3.5" y="13" width="7.5" height="7.5" rx="1.2"/><rect x="13" y="13" width="7.5" height="7.5" rx="1.2"/>',
    "diff": '<rect x="4" y="3" width="16" height="18" rx="2.5"/><path d="M12 6.5v6M9 9.5h6M9 16.5h6"/>',
    "pdf": '<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5M9 13h6M9 17h4"/>',
    "layers": '<path d="M12 3.5l8.5 4.5-8.5 4.5L3.5 8 12 3.5z"/><path d="M3.5 12.5l8.5 4.5 8.5-4.5M3.5 16.5l8.5 4.5 8.5-4.5"/>',
    "filter": '<path d="M4 5h16l-6.2 7.6V19l-3.6-1.8v-4.6L4 5z"/>',
    "book": '<path d="M5 19.5v-14A2.5 2.5 0 0 1 7.5 3H19v14H7.5A2.5 2.5 0 0 0 5 19.5zm0 0A2.5 2.5 0 0 0 7.5 22H19M9 7.5h6"/>',
    "shield": '<path d="M12 3l7 3v5.5c0 4.4-3 8-7 9.5-4-1.5-7-5.1-7-9.5V6l7-3z"/><path d="M9 12l2.2 2.2L15.2 10"/>',
    "server": '<rect x="3.5" y="4" width="17" height="6.5" rx="1.8"/><rect x="3.5" y="13.5" width="17" height="6.5" rx="1.8"/><path d="M7.5 7.25h.01M7.5 16.75h.01"/>',
    "globe": '<circle cx="12" cy="12" r="8.5"/><path d="M3.5 12h17M12 3.5c2.4 2.5 3.5 5.4 3.5 8.5s-1.1 6-3.5 8.5c-2.4-2.5-3.5-5.4-3.5-8.5s1.1-6 3.5-8.5z"/>',
    "folders": '<path d="M3.5 7.5V17a2 2 0 0 0 2 2h13a2 2 0 0 0 2-2V9.5a2 2 0 0 0-2-2h-6.5L10 5H5.5a2 2 0 0 0-2 2z"/><path d="M8 13h8"/>',
    "diagram": '<rect x="3.5" y="3.5" width="6" height="6" rx="1.4"/><rect x="14.5" y="14.5" width="6" height="6" rx="1.4"/><path d="M6.5 9.5V14a3 3 0 0 0 3 3h5M14.5 6.5h3a3 3 0 0 1 3 3"/>',
    "gauge": '<path d="M4.4 17.5a8.5 8.5 0 1 1 15.2 0"/><path d="M12 14.2l4.2-4.4"/><circle cx="12" cy="14.5" r="1.3"/>',
    "memory": '<rect x="6" y="6" width="12" height="12" rx="2"/><path d="M9.5 3v3M14.5 3v3M9.5 18v3M14.5 18v3M3 9.5h3M3 14.5h3M18 9.5h3M18 14.5h3"/>',
    "size": '<path d="M5 8.5h14l-1.3 10.7a2 2 0 0 1-2 1.8H8.3a2 2 0 0 1-2-1.8L5 8.5z"/><path d="M9 8.5a3 3 0 0 1 6 0"/>',
    "equal": '<circle cx="12" cy="12" r="8.5"/><path d="M8.5 10h7M8.5 14h7"/>',
    "equal-ok": '<circle cx="12" cy="12" r="8.5"/><path d="M8.5 12.2l2.4 2.4 4.6-4.8"/>',
    "differs": '<circle cx="12" cy="12" r="8.5"/><path d="M8.5 10h7M8.5 14h7M14.2 7.2l-4.4 9.6"/>',
    "skip": '<circle cx="12" cy="12" r="8.5"/><path d="M8.5 12h7"/>',
    "arrow": '<path d="M5 12h13M13 7l5 5-5 5"/>',
    "repo": '<circle cx="6" cy="5" r="2.2"/><circle cx="6" cy="19" r="2.2"/><circle cx="18" cy="8" r="2.2"/><path d="M6 7.2v9.6M18 10.2c0 4.3-5.2 3.4-10.4 6.9"/>',
    "moon": '<path d="M19.5 14.6A8 8 0 0 1 9.4 4.5a8 8 0 1 0 10.1 10.1z"/>',
    "sun": '<circle cx="12" cy="12" r="4"/><path d="M12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2M5.3 5.3l1.4 1.4M17.3 17.3l1.4 1.4M5.3 18.7l1.4-1.4M17.3 6.7l1.4-1.4"/>',
    "copy": '<rect x="8.5" y="8.5" width="11" height="11" rx="2.5"/><path d="M15.5 8.5v-2a2 2 0 0 0-2-2h-7a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h2"/>',
    "check": '<path d="M5 12.5l4.5 4.5L19 7.5"/>',
    "play": '<path d="M7.5 5.5v13l10.5-6.5-10.5-6.5z"/>',
    "search": '<circle cx="11" cy="11" r="6.5"/><path d="M16 16l4.5 4.5"/>',
    "replay": '<path d="M4.5 12a7.5 7.5 0 1 0 2.2-5.3M4.5 4.5v4.2h4.2"/>',
    "github": '<path d="M9 19c-4.3 1.4-4.3-2.5-6-3m12 5v-3.5c0-1 .1-1.4-.5-2 2.8-.3 5.5-1.4 5.5-6a4.6 4.6 0 0 0-1.3-3.2 4.2 4.2 0 0 0-.1-3.2s-1.1-.3-3.5 1.3a12.3 12.3 0 0 0-6.2 0C6.5 2.8 5.4 3.1 5.4 3.1a4.2 4.2 0 0 0-.1 3.2A4.6 4.6 0 0 0 4 9.5c0 4.6 2.7 5.7 5.5 6-.6.6-.6 1.2-.5 2V21"/>',
    "minus": '<path d="M6 12h12"/>',
    # Formats
    "markdown": '<rect x="2.5" y="5.5" width="19" height="13" rx="2.5"/><path d="M6 15V9l2.5 3L11 9v6M15.5 9v6M13.5 13l2 2 2-2"/>',
    "latex": '<path d="M17.5 5.5h-11l6 6.5-6 6.5h11"/>',
    "docx": '<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5M8.5 12l1.5 5 2-4 2 4 1.5-5"/>',
    "html": '<path d="M5 3.5h14l-1.4 15L12 20.5l-5.6-2L5 3.5z"/><path d="M15 8H9.2l.3 3.5h5.2l-.4 3.6-2.3.8-2.3-.8"/>',
    "epub": '<path d="M12 6.5C10.3 5 7.8 4.5 4 4.5v13c3.8 0 6.3.5 8 2 1.7-1.5 4.2-2 8-2v-13c-3.8 0-6.3.5-8 2z"/><path d="M12 6.5v13"/>',
    "jupyter": '<circle cx="12" cy="12" r="3"/><path d="M4.5 8.5c2-3.8 13-3.8 15 0M4.5 15.5c2 3.8 13 3.8 15 0"/><circle cx="18.5" cy="4.5" r="1"/><circle cx="5.5" cy="19.5" r="1"/>',
    "org": '<path d="M4.5 6h4M4.5 12h4M4.5 18h4"/><path d="M11.5 6h8M13.5 12h6M13.5 18h6M11.5 6v12"/>',
    "rst": '<path d="M5 5.5h14M5 9.5h14M5 13.5h9M5 17.5h11"/><path d="M17.5 13.5l2 2-2 2"/>',
    "typst": '<path d="M5 6.5V5h14v1.5M12 5v14M9.5 19h5"/>',
    "json": '<path d="M8.5 4.5c-2 0-2.5 1-2.5 2.5v2.2c0 1.3-.8 2.3-2 2.8 1.2.5 2 1.5 2 2.8V17c0 1.5.5 2.5 2.5 2.5M15.5 4.5c2 0 2.5 1 2.5 2.5v2.2c0 1.3.8 2.3 2 2.8-1.2.5-2 1.5-2 2.8V17c0 1.5-.5 2.5-2.5 2.5"/>',
    "slides": '<rect x="3" y="4" width="18" height="12" rx="2"/><path d="M12 16v4M8.5 20h7M7.5 12.5l3-3 2.5 2.5 3.5-3.5"/>',
    "table": '<rect x="3.5" y="4.5" width="17" height="15" rx="2.2"/><path d="M3.5 9.5h17M3.5 14.5h17M9.5 9.5v10"/>',
    "more": '<circle cx="6" cy="12" r="1.2"/><circle cx="12" cy="12" r="1.2"/><circle cx="18" cy="12" r="1.2"/>',
    # Workflows
    "chunk": '<rect x="4" y="3.5" width="16" height="5" rx="1.5"/><rect x="4" y="10" width="16" height="5" rx="1.5"/><rect x="4" y="16.5" width="10" height="4" rx="1.5"/>',
    "build": '<rect x="3.5" y="4" width="17" height="4" rx="1.4"/><rect x="3.5" y="10" width="11" height="4" rx="1.4"/><rect x="3.5" y="16" width="14" height="4" rx="1.4"/>',
    "lint": '<path d="M4 6.5l1.5 1.5L8.5 5M4 12.5l1.5 1.5 3-3M11.5 6.5h8.5M11.5 12.5h8.5M11.5 18.5h8.5"/><circle cx="6" cy="18.5" r="1.6"/>',
    "watch": '<path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z"/><circle cx="12" cy="12" r="3"/>',
    "tree": '<rect x="9" y="3" width="6" height="4.5" rx="1.2"/><rect x="3" y="16.5" width="6" height="4.5" rx="1.2"/><rect x="15" y="16.5" width="6" height="4.5" rx="1.2"/><path d="M12 7.5v4.5M6 16.5v-2.5a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v2.5"/>',
    "quote": '<path d="M5 18c2.5-1 4-3 4-6V7H5v5h3M15 18c2.5-1 4-3 4-6V7h-4v5h3"/>',
    "brush": '<path d="M14.5 4.5l5 5-7.5 7.5-5-5 7.5-7.5z"/><path d="M7 12l-2.5 2.5c-1 1-1 4.5-1 6 1.5 0 5 0 6-1L12 17"/>',
    # Bindings and places to run
    "rust": '<circle cx="12" cy="12" r="6.5"/><circle cx="12" cy="12" r="2.2"/><path d="M12 2.5v3M12 18.5v3M2.5 12h3M18.5 12h3M5.3 5.3l2.1 2.1M16.6 16.6l2.1 2.1M5.3 18.7l2.1-2.1M16.6 7.4l2.1-2.1"/>',
    "python": '<path d="M12 3.5c-4 0-4 1.7-4 3V9h4.5v1H6c-1.8 0-3 1.4-3 4s1.2 4 3 4h2v-2.5c0-1.4 1.1-2.5 2.5-2.5h4c1.4 0 2.5-1.1 2.5-2.5v-3c0-1.3-1-3-5-3z"/><path d="M12 20.5c4 0 4-1.7 4-3V15h-4.5v-1H18c1.8 0 3-1.4 3-4"/><circle cx="10" cy="6.3" r=".6"/>',
    "node": '<path d="M12 2.8l8 4.6v9.2l-8 4.6-8-4.6V7.4l8-4.6z"/><path d="M10 9.5v5c0 1-1.5 1.5-2.5.8M16 10c-.5-.6-1.4-.9-2.3-.7-1.2.3-1.2 1.8.1 2.1l1.2.3c1.3.3 1.3 2-.1 2.3-.9.2-1.9-.1-2.4-.8"/>',
    "wasm": '<path d="M9 3.5H5a1.5 1.5 0 0 0-1.5 1.5v14A1.5 1.5 0 0 0 5 20.5h14a1.5 1.5 0 0 0 1.5-1.5V5A1.5 1.5 0 0 0 19 3.5h-4a3 3 0 0 1-6 0z"/><path d="M6.5 11.5l1.2 5 1.6-4 1.6 4 1.2-5M14 16.5l1.6-5 1.6 5M14.6 15h2"/>',
    "plug": '<path d="M9 3.5v4M15 3.5v4M6.5 7.5h11v3a5.5 5.5 0 0 1-11 0v-3zM12 16v4.5"/>',
    "actions": '<circle cx="12" cy="12" r="8.5"/><path d="M10 8.5l5.5 3.5-5.5 3.5v-7z"/>',
    # Metrics and properties
    "bolt": '<path d="M13 2.5L5 13.5h6.5L10.5 21.5 19 10h-6.5L13 2.5z"/>',
    "lock": '<rect x="5" y="10.5" width="14" height="10" rx="2.2"/><path d="M8 10.5V7.5a4 4 0 0 1 8 0v3M12 14.5v2.5"/>',
    "cpu": '<rect x="7" y="7" width="10" height="10" rx="1.8"/><path d="M10 10h4v4h-4zM9.5 3.5V7M14.5 3.5V7M9.5 17v3.5M14.5 17v3.5M3.5 9.5H7M3.5 14.5H7M17 9.5h3.5M17 14.5h3.5"/>',
    "chevron": '<path d="M9.5 6.5l5.5 5.5-5.5 5.5"/>',
    "sparkle": '<path d="M12 3.5c.8 4.5 3.5 7.2 8 8-4.5.8-7.2 3.5-8 8-.8-4.5-3.5-7.2-8-8 4.5-.8 7.2-3.5 8-8z"/>',
}


def icon(name: str, css: str = "icon") -> str:
    """Returns one icon as an inline SVG element that screen readers skip."""
    return (
        f'<svg class="{css}" viewBox="0 0 24 24" aria-hidden="true" focusable="false" fill="none" '
        f'stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">{PATHS[name]}</svg>'
    )


# Press ornaments of the homepage. They are drawings, not icons: a printer's
# registration target and a fleuron that opens each section rule. CSS sets
# their colors, so the vermilion and ink stay in one place.
ORNAMENTS = {
    "registration": (
        "0 0 24 24",
        '<circle cx="12" cy="12" r="6.5"/><path d="M12 1v22M1 12h22"/><circle class="orn-dot" cx="12" cy="12" r="2.2"/>',
    ),
    "fleuron": (
        "0 0 56 24",
        '<path d="M20 12c-4-6.5-11-7.5-17-3 3 1.5 5 4.5 5 3s-2 1.5-5 3c6 4.5 13 3.5 17-3z"/>'
        '<path d="M36 12c4-6.5 11-7.5 17-3-3 1.5-5 4.5-5 3s2 1.5 5 3c-6 4.5-13 3.5-17-3z"/>'
        '<path class="orn-dot" d="M28 5.5l6.5 6.5-6.5 6.5-6.5-6.5z"/>',
    ),
}


def ornament(name: str) -> str:
    """Returns one press ornament as an inline SVG element that screen readers skip."""
    view_box, body = ORNAMENTS[name]
    return (
        f'<svg class="orn orn-{name}" viewBox="{view_box}" aria-hidden="true" focusable="false" fill="none" '
        f'stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">{body}</svg>'
    )
