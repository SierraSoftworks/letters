---
type: home

hero:
    name: Letters
    tagline: A local-first document editor for the desktop and the browser.
    image:
        src: /icon.png
        alt: The Letters icon
    actions:
        - theme: brand
          text: Get Started
          link: /guide/
        - theme: alt
          text: Download
          link: https://github.com/SierraSoftworks/letters/releases/latest

features:
    - title: Your Files
      details: |
        Every document is one .let file on your disk holding its text, pictures, comments and whole
        history. It syncs through any folder service and opens with no server at all.

    - title: Write and Review
      details: |
        Tables, figures, maths, code and callouts, typed with Markdown shorthand. Comments, a history of
        every version, and side by side review of copies that diverged.

    - title: A Server You Host
      details: |
        One static binary adds sign-in, sharing, links and live editing from the desktop app or the
        browser. Take it away and every file still opens.
---

<Screenshot name="editor" alt="A document open in Letters, with a table, a formula, a comment and two other people's carets" />

Letters is a local-first document editor for macOS, Linux, Windows and the browser. One engine draws
the same page everywhere, and a document never depends on a service to be read.

```sh
letters notes.let                        # open a document
letters export --to pdf notes.let        # md, html, docx, pdf, or clean for a copy with no history
letters import --recursive ~/Documents   # bring in Markdown and Word files
```

<ClientOnly>
    <Contributors repo="SierraSoftworks/letters" />
    <Releases repo="SierraSoftworks/letters" />
</ClientOnly>
