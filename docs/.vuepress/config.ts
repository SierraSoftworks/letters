import { cpSync } from "node:fs";

import { defineUserConfig, PageHeader } from "vuepress";
import { viteBundler } from "@vuepress/bundler-vite";
import { defaultTheme } from "@vuepress/theme-default";
import { path } from "@vuepress/utils";

import { registerComponentsPlugin } from "@vuepress/plugin-register-components";

// The screenshots are the README's: one copy in the repository, served from here.
cpSync(path.resolve(__dirname, "../../assets/screenshots"), path.resolve(__dirname, "./public/screenshots"), {
    recursive: true,
});

function htmlDecode(input: string): string {
    return input.replace("&#39;", "'").replace("&amp;", "&").replace("&quot;", '"');
}

function fixPageHeader(header: PageHeader) {
    header.title = htmlDecode(header.title);
    header.children.forEach((child) => fixPageHeader(child));
}

const sections = {
    guide: {
        text: "Getting Started",
        items: [
            { link: "/guide/README.md" },
            { link: "/guide/installation.md" },
            { link: "/guide/command-line.md" },
            { link: "/guide/settings.md" },
        ],
    },
    writing: {
        text: "Writing",
        items: [
            { link: "/writing/README.md" },
            { link: "/writing/shorthand.md" },
            { link: "/writing/shortcuts.md" },
        ],
    },
    documents: {
        text: "Documents",
        items: [
            { link: "/documents/README.md" },
            { link: "/documents/reviewing.md" },
            { link: "/documents/converting.md" },
            { link: "/documents/safe-mode.md" },
            { link: "/documents/passwords.md" },
        ],
    },
    sharing: {
        text: "Sharing",
        items: [
            { link: "/sharing/README.md" },
            { link: "/sharing/links.md" },
        ],
    },
    server: {
        text: "Server",
        items: [
            { link: "/server/README.md" },
            { link: "/server/tailscale.md" },
            { link: "/server/operating.md" },
        ],
    },
};

export default defineUserConfig({
    lang: "en-GB",
    title: "Letters",
    description: "A local-first document editor for the desktop and the browser.",

    head: [
        ["meta", {
            name: "description",
            content: "Documentation for Letters, a local-first document editor with a server you host yourself.",
        }],
        ["link", { rel: "icon", href: "/favicon.ico" }],
        ["link", { rel: "apple-touch-icon", href: "/apple-touch-icon.png" }],
        ["script", {
            async: "",
            src: "https://analytics.sierrasoftworks.com/tracker.js",
            "data-api": "https://analytics.sierrasoftworks.com",
            "data-auto-capture-exceptions": "true",
        }],
    ],

    // The theme helper imports a VuePress `@temp` module, which only resolves when
    // it is bundled into the SSR build rather than loaded from node_modules.
    bundler: viteBundler({
        viteOptions: { ssr: { noExternal: ["@vuepress/theme-helper"] } },
    }),

    extendsPage(page, _app) {
        const fixedHeaders = page.headers || [];
        fixedHeaders.forEach((header) => fixPageHeader(header));
    },

    theme: defaultTheme({
        logo: "/icon.png",

        socialLinks: [
            { icon: "github", link: "https://github.com/SierraSoftworks/letters" },
        ],

        editLink: {
            pattern: "https://github.com/SierraSoftworks/letters/edit/main/docs/:path",
            text: "Edit this page on GitHub",
        },

        nav: [
            { text: "Getting Started", link: "/guide/" },
            { text: "Writing", link: "/writing/" },
            { text: "Documents", link: "/documents/" },
            { text: "Sharing", link: "/sharing/" },
            { text: "Server", link: "/server/" },
            {
                text: "Download",
                link: "https://github.com/SierraSoftworks/letters/releases/latest",
                target: "_blank",
            },
            {
                text: "Report an Issue",
                link: "https://github.com/SierraSoftworks/letters/issues/new",
                target: "_blank",
            },
        ],

        sidebar: {
            "/guide/": [sections.guide],
            "/writing/": [sections.writing],
            "/documents/": [sections.documents],
            "/sharing/": [sections.sharing],
            "/server/": [sections.server],
        },
    }),

    plugins: [
        registerComponentsPlugin({
            componentsDir: path.resolve(__dirname, "./components"),
        }),
    ],
});
