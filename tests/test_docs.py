"""Docs agree with the code: rule pages and table match ``RULES``, examples are
rewritten, links resolve, and ``>>>`` examples in the Python API page and in
``sqlty`` docstrings run.

Code blocks with assertions are mdtests, collected by ``tests/_mdtest``.
"""

from __future__ import annotations

import ast
import base64
import doctest
import importlib
import importlib.util
import itertools
import json
import pkgutil
import re
import subprocess
import sys
import tomllib
import urllib.request
import zlib
from pathlib import Path
from typing import Any, cast

import pytest
import yaml
from pygments.lexers import get_lexer_by_name

import sqlty
from sqlty import _core
from sqlty.core import Settings, check_source, rewrite_source
from tests._core_views import NAME_RULES, RULES
from tests._tstrings import READ, unreadable

POLICY_RULES = {"permissive-policy", "user-editable-policy"}

ROOT = Path(__file__).resolve().parent.parent
RULE_DOCS = ROOT / "docs" / "reference" / "rules"
EXAMPLES = sorted(p for p in (ROOT / "examples").glob("0*") if p.is_dir())
MODULES = sorted(
    m.name
    for m in pkgutil.walk_packages(sqlty.__path__, "sqlty.")
    if not m.name.endswith("__main__") and m.name != "sqlty._core"
)
WITH_EXAMPLES = {"sqlty", "sqlty.core"}


def test_rules_table() -> None:
    text = (ROOT / "docs" / "reference" / "rules.md").read_text()
    rows = re.findall(
        r"^\| \[`([\w-]+)`\]\(rules/\1\.md\) \| ([\w ]+) \| (\w+) \| (\w+) \|", text, re.M
    )
    assert sorted(rows) == sorted(
        (r.name, r.group, r.default_severity, "yes" if r.fixable else "no") for r in RULES.values()
    )


@pytest.mark.parametrize(
    "path",
    [ROOT / "AGENTS.md", *sorted((ROOT / ".claude" / "rules").glob("*.md"))],
    ids=lambda p: p.name,
)
def test_agent_instructions_fit_the_recommended_size(path: Path) -> None:
    assert len(path.read_text().splitlines()) < 200


def test_agent_instructions_fit_what_codex_reads() -> None:
    assert len((ROOT / "AGENTS.md").read_bytes()) <= 32 * 1024


@pytest.mark.parametrize(
    "path",
    sorted(
        [*(ROOT / ".claude" / "skills").glob("*/SKILL.md"), *(ROOT / "skills").glob("*/SKILL.md")]
    ),
    ids=lambda p: p.parent.name,
)
def test_skills_fit_the_recommended_size(path: Path) -> None:
    text = path.read_text()
    description = re.search(r"^description: (.+)$", text, re.M)
    assert description is not None
    assert len(description[1]) <= 1024
    assert len(text.splitlines()) < 500


def test_generated_reference_is_current() -> None:
    stale = [p.name for p in _script("generate_docs").generate(check=True)]
    assert not stale, f"run `make generate-docs`: {stale} out of date"


def test_a_pattern_is_described_in_words() -> None:
    section = _script("generate_docs").pattern_section(
        {
            "match": [
                "ALTER __kind __name __rest",
                "column __name varchar(__n)",
                "column __name char(__n)",
            ],
            "where": {"kind": ["ROLE", "USER"], "name": "scalar"},
            "except": {"n": ["1"]},
            "contains": ["SUPERUSER", "PASSWORD __value"],
            "lacks": ["FOR"],
            "message": "unused",
            "fix": {"type": "TEXT"},
        }
    )
    assert section.splitlines() == [
        "- `ALTER <kind> <name> ...`, a column `<name> varchar(<n>)` or `<name> char(<n>)`",
        "    - `<kind>` is `ROLE` or `USER`",
        "    - `<name>` is a column that is no array",
        "    - `...` contains `SUPERUSER` or `PASSWORD <value>`",
        "    - `<n>` is not `1`",
        "    - `...` does not contain `FOR`",
        "    - `--fix` changes the type to `TEXT`",
    ]


def test_a_pattern_of_an_expression_is_described_in_words() -> None:
    section = _script("generate_docs").pattern_section(
        {
            "match": "compare __column = __value",
            "where": {"column": ["*password*", "*passwd*"]},
            "contains": ["md5(__rest)"],
            "message": "unused",
        }
    )
    assert section.splitlines() == [
        "- a comparison `<column> = <value>`",
        "    - `<column>` contains `password` or `passwd`",
        "    - `<value>` contains `md5(...)`, at any depth",
    ]


def test_cli_reference_lists_every_command_and_option() -> None:
    from sqlty._core import cli_reference

    page = (ROOT / "docs" / "reference" / "cli.md").read_text()
    for name, usage, options in cli_reference():
        assert name == "sqlty" or f"## `sqlty {name}`" in page, name
        assert f"```text\n{usage}\n```" in page, usage
        for option, _ in options:
            assert f"| `{option}` |" in page, (name, option)


def _script(name: str) -> Any:
    spec = importlib.util.spec_from_file_location(name, ROOT / "scripts" / f"{name}.py")
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


def test_migration_safety_lists_every_migration_rule() -> None:
    text = (ROOT / "docs" / "migration-safety.md").read_text()
    listed = set(re.findall(r"^\| \[`([\w-]+)`\]\(reference/rules/\1\.md\) \|", text, re.M))
    assert listed == {
        r.name
        for r in RULES.values()
        if r.group in {"Migration", "Schema style"}
        or r.group == "Security"
        and r.name not in {*NAME_RULES, *POLICY_RULES}
    }


def test_indexnow_lists_added_changed_and_removed_pages() -> None:
    indexnow = _script("indexnow")
    old = """<url><loc>https://x/a/</loc><lastmod>1</lastmod></url>
<url><loc>https://x/b/</loc><lastmod>1</lastmod></url>
<url><loc>https://x/c/</loc><lastmod>1</lastmod></url>"""
    new = """<url><loc>https://x/a/</loc><lastmod>1</lastmod></url>
<url><loc>https://x/b/</loc><lastmod>2</lastmod></url>
<url><loc>https://x/d/</loc><lastmod>1</lastmod></url>"""

    assert indexnow.changed(old, new) == ["https://x/b/", "https://x/d/", "https://x/c/"]
    assert indexnow.changed(new, new) == []
    assert indexnow.changed("", "<loc>https://x/?a=1&amp;b=2</loc>") == ["https://x/?a=1&b=2"]


def test_indexnow_posts_the_key_host_and_urls(monkeypatch: pytest.MonkeyPatch) -> None:
    indexnow = _script("indexnow")
    sent: list[object] = []

    class Response:
        status = 202

        def __enter__(self) -> Response:
            return self

        def __exit__(self, *args: object) -> None:
            pass

    def urlopen(request: urllib.request.Request, timeout: float) -> Response:
        sent.append(json.loads(cast("bytes", request.data)))
        return Response()

    monkeypatch.setattr(indexnow.urllib.request, "urlopen", urlopen)

    assert indexnow.submit(["https://x.dev/a/", "https://x.dev/b/"]) == 202
    assert sent == [
        {"host": "x.dev", "key": indexnow.KEY, "urlList": ["https://x.dev/a/", "https://x.dev/b/"]}
    ]


def test_indexnow_key_is_served_at_the_site_root() -> None:
    key = _script("indexnow").KEY

    assert re.fullmatch(r"[A-Za-z0-9-]{8,128}", key)
    assert (ROOT / "docs" / f"{key}.txt").read_text().strip() == key


def test_home_same_as_links_are_published_channels() -> None:
    page = (ROOT / "overrides" / "main.html").read_text()
    same_as = re.findall(
        r'^\s+"(https://[^"]+)",?$', page.split('"sameAs": [', 2)[1].split("]")[0], re.M
    )
    published = "".join(
        path.read_text()
        for path in [*ROOT.glob("docs/**/*.md"), *ROOT.glob("**/README.md")]
        if "node_modules" not in path.parts and "target" not in path.parts
    )
    assert len(same_as) >= 4
    assert [url for url in same_as if url not in published] == []


def test_robots_txt_has_only_fields_google_understands() -> None:
    lines = (ROOT / "docs" / "robots.txt").read_text().splitlines()
    fields = {line.split(":", 1)[0].lower() for line in lines if line and not line.startswith("#")}

    assert fields <= {"user-agent", "allow", "disallow", "sitemap"}


def test_structured_data_dates_are_utc(monkeypatch: pytest.MonkeyPatch) -> None:
    script = _script("structured_data")
    log = "\0" + "2026-11-23T09:42:28+01:00\n\ndocs/faq.md\n"
    monkeypatch.setattr(script, "git", lambda *args: "false" if "rev-parse" in args else log)
    assert script.modified() == {"docs/faq.md": "2026-11-23T08:42:28Z"}


def test_structured_data_lists_the_problems_a_page_solves() -> None:
    script = _script("structured_data")
    page = script.parse(
        '<link rel="canonical" href="https://example.com/recipes/eslint/"><article>'
        '<h2 id="what-it-solves">What it solves</h2><p>Intro.</p>'
        '<h3 id="drift">Row types drift<a class="headerlink" href="#drift">#</a></h3>'
        "<p>The schema <code>--fix</code> writes them.</p>"
        '<h2 id="configure">Configure</h2><h3 id="options">Options</h3></article>'
    )
    assert script.faq(page, script.subsections(page, "what-it-solves"))["mainEntity"] == [
        {
            "@type": "Question",
            "name": "Row types drift",
            "acceptedAnswer": {
                "@type": "Answer",
                "text": "The schema --fix writes them.",
                "url": "https://example.com/recipes/eslint/#drift",
            },
        }
    ]


def test_structured_data_of_a_comparison_page(tmp_path: Path) -> None:
    script = _script("structured_data")
    root = "https://example.com/"
    (tmp_path / "vs-x").mkdir()
    (tmp_path / "index.html").write_text(
        f'<link rel="canonical" href="{root}"><meta property="og:site_name" content="SQLTy">'
    )
    page = tmp_path / "vs-x" / "index.html"
    page.write_text(
        f'<head><title>SQLTy vs X - SQLTy</title><link rel="canonical" href="{root}vs-x/">'
        '<meta name="keywords" content="x alternative, typed SQL"></head>'
        '<a href="https://github.com/o/r/edit/main/docs/vs-x.md">Edit</a><article>'
        '<h1>SQLTy vs X</h1><h2 id="common-questions">Common questions</h2>'
        '<h3 id="both">Can I use both?</h3><p>Yes.</p></article>'
    )
    script.json_ld(tmp_path, {})
    scripts = page.read_text().split('<script type="application/ld+json">')[1:]
    blocks = [json.loads(s.split("</script>", 1)[0]) for s in scripts]
    assert [b["@type"] for b in blocks] == ["BreadcrumbList", "TechArticle", "FAQPage"]
    assert blocks[1]["keywords"] == "x alternative, typed SQL"
    assert blocks[2]["mainEntity"][0]["name"] == "Can I use both?"


def test_structured_data_of_an_installation_page(tmp_path: Path) -> None:
    script = _script("structured_data")
    root = "https://example.com/"
    (tmp_path / "installation" / "go").mkdir(parents=True)
    (tmp_path / "index.html").write_text(
        f'<link rel="canonical" href="{root}"><meta property="og:site_name" content="SQLTy">'
    )
    page = tmp_path / "installation" / "go" / "index.html"
    page.write_text(
        f'<head><title>Go - SQLTy</title><link rel="canonical" href="{root}installation/go/">'
        '</head><a href="https://github.com/o/r/edit/main/docs/installation/go.md">Edit</a>'
        '<article><h1>Go</h1><h2 id="common-questions">Common questions</h2>'
        '<h3 id="cgo">Does it need cgo?</h3><p>No.</p></article>'
    )
    script.json_ld(tmp_path, {})
    scripts = page.read_text().split('<script type="application/ld+json">')[1:]
    blocks = [json.loads(s.split("</script>", 1)[0]) for s in scripts]
    assert [b["@type"] for b in blocks] == ["BreadcrumbList", "FAQPage"]
    assert blocks[1]["mainEntity"][0]["name"] == "Does it need cgo?"


def test_structured_data_groups_rules_in_llms_txt() -> None:
    script = _script("structured_data")
    root = "https://example.com/"
    rule = "- [{0}](<https://example.com/reference/rules/{0}/index.md>): summary\n".format
    text = (
        "## Reference\n\n- [Rules](<https://example.com/reference/rules/index.md>)\n"
        + rule("table-rewrite")
        + rule("unknown-column")
        + rule("missing-concurrently")
        + "\n## Guide\n"
    )
    assert script.group_rules(text, root) == (
        "## Reference\n\n- [Rules](<https://example.com/reference/rules/index.md>)\n"
        "\n## Name, join and schema rules\n\n"
        + rule("unknown-column")
        + "\n## Zero-downtime PostgreSQL migration rules\n\n"
        + rule("missing-concurrently")
        + rule("table-rewrite")
        + "\n## Guide\n"
    )


@pytest.mark.parametrize("page", sorted((ROOT / "docs").rglob("*.md")), ids=lambda p: p.stem)
def test_playground_links_hold_their_example(page: Path) -> None:
    links = _script("playground_links")
    for session in filter(None, links.examples(page.read_text())):
        if unreadable(session["source"]):
            continue
        ast.parse(session["source"])
        assert json.loads(zlib.decompress(base64.urlsafe_b64decode(links.encode(session) + "==")))
        settings = tomllib.loads(session["config"])
        check_source(
            session["source"],
            Settings(
                dialect=session["dialect"],
                schema_sql=session["schema"] or None,
                rules=settings.get("rules"),
                import_style=settings.get("import-style"),
            ),
        )


def test_playground_link_of_a_rule_example() -> None:
    links = _script("playground_links")
    text = (RULE_DOCS / "sqruff.md").read_text()
    session = links.examples(text)[0]
    assert session["config"] == '[rules]\nsqruff = "warn"\n'
    assert session["source"].startswith("from sqlty import SQL\n\nquery = SQL[tuple[str, int]]")
    found = check_source(session["source"], Settings(rules={"sqruff": "warn"}))
    assert [d["rule"] for d in found] == ["sqruff"]
    html = '<div class="language-python highlight"><pre><code>q</code></pre></div>'
    linked = links.link(html, [None, session], "../")
    assert linked == html
    linked = links.link(html * 2, [None, session], "../")
    assert linked.count('href="../playground/#') == 1


def test_readme_playground_links_are_current() -> None:
    links = _script("playground_links")
    text = (ROOT / "python" / "README.md").read_text()
    current = {links.encode(session) for session in filter(None, links.examples(text))}
    linked = re.findall(r"https://sqlty\.kuncar\.dev/playground/#([\w-]+)", text)
    assert linked
    assert set(linked) <= current


def test_every_recipe_is_in_llms_txt() -> None:
    sections = tomllib.loads((ROOT / "zensical.toml").read_text())["project"]["plugins"]["llmstxt"][
        "sections"
    ]
    listed = {
        p if isinstance(p, str) else next(iter(p)) for pages in sections.values() for p in pages
    }
    recipes = {f"recipes/{page.name}" for page in (ROOT / "docs" / "recipes").glob("*.md")}
    assert recipes <= listed


def test_config_key_docs_cover_every_key() -> None:
    docs = _script("generate_docs")
    assert list(docs.KEY_DOCS) == [*_core.TOOL_KEYS, *_core.DISCOVERY_KEYS]
    assert list(docs.FUNCTION_KEY_DOCS) == list(_core.FUNCTION_KEYS)


@pytest.mark.skipif(not READ, reason="its examples use t-strings")
def test_python_api_doctest() -> None:
    path = ROOT / "docs" / "reference" / "python-api.md"
    text = "\n".join(
        "" if line.lstrip().startswith("```") else line for line in path.read_text().splitlines()
    )
    test = doctest.DocTestParser().get_doctest(text, {}, path.name, str(path), 0)
    result = doctest.DocTestRunner(optionflags=doctest.ELLIPSIS).run(test)
    assert result.attempted > 0
    assert result.failed == 0


def test_python_api_table_lists_every_core_function() -> None:
    import sqlty.core

    text = (ROOT / "docs" / "reference" / "python-api.md").read_text().split("## `sqlty.core`")[1]
    documented = set(re.findall(r"^\| `(\w+)\(", text, re.MULTILINE))
    public = {
        name
        for name, value in vars(sqlty.core).items()
        if name.islower()
        and not name.startswith("_")
        and callable(value)
        and getattr(value, "__module__", None) in ("sqlty.core", "sqlty._core")
    }
    assert documented == public
    assert public <= set(sqlty.core.__all__)


@pytest.mark.parametrize(
    "name", ["sqlty", "sqlty.drivers.psycopg", "sqlty.drivers.asyncpg", *MODULES]
)
def test_module_doctests(name: str, monkeypatch: pytest.MonkeyPatch) -> None:
    """``>>>`` examples in docstrings match what the code returns."""
    monkeypatch.chdir(ROOT)
    module = importlib.import_module(name)
    runner = doctest.DocTestRunner(optionflags=doctest.ELLIPSIS)
    for test in doctest.DocTestFinder().find(module):
        if not any(unreadable(example.source) for example in test.examples):
            runner.run(test)
    result = runner.summarize(verbose=False)
    assert result.failed == 0
    assert result.attempted > 0 or name not in WITH_EXAMPLES


def test_pygments_lexer_colors_sql_in_query_strings() -> None:
    lexer = get_lexer_by_name("sqlty")
    source = 'name = "é"\nq = "--sql\\nSELECT \'ü\' FROM users WHERE id = $1"\n'
    tokens = [(str(kind), text) for kind, text in lexer.get_tokens(source) if text.strip()]
    assert "".join(text for _, text in lexer.get_tokens(source)) == source
    assert tokens[2:] == [
        ("Token.Literal.String.Double", '"'),
        ("Token.Literal.String.Double", "é"),
        ("Token.Literal.String.Double", '"'),
        ("Token.Name", "q"),
        ("Token.Operator", "="),
        ("Token.Literal.String.Double", '"'),
        ("Token.Comment.Single", "--sql"),
        ("Token.Literal.String.Escape", "\\n"),
        ("Token.Keyword", "SELECT"),
        ("Token.Literal.String.Single", "'"),
        ("Token.Literal.String.Single", "ü"),
        ("Token.Literal.String.Single", "'"),
        ("Token.Keyword", "FROM"),
        ("Token.Literal.String.Double", " users "),
        ("Token.Keyword", "WHERE"),
        ("Token.Literal.String.Double", " id "),
        ("Token.Operator", "="),
        ("Token.Name.Variable", "$1"),
        ("Token.Literal.String.Double", '"'),
    ]


def test_rule_docs() -> None:
    assert {p.stem for p in RULE_DOCS.glob("*.md")} == set(RULES)
    orders: list[int] = []
    groups: dict[int, str] = {}
    for rule in RULES.values():
        text = (RULE_DOCS / f"{rule.name}.md").read_text()
        _, front, page = text.split("---\n", 2)
        meta = yaml.safe_load(front)
        assert meta["severity"] == rule.default_severity
        assert (meta["fixable"], meta["group"], meta["summary"]) == (
            rule.fixable,
            rule.group.lower().replace(" ", "-"),
            rule.description,
        )
        orders.append(meta["order"])
        groups[meta["order"]] = meta["group"]
        assert page.splitlines()[:4] == [
            "",
            f"# {rule.name}",
            "",
            f"Default severity: **{rule.default_severity}**",
        ]
    assert orders == sorted(set(orders))
    blocks = [group for group, _ in itertools.groupby(groups[order] for order in sorted(groups))]
    assert blocks == list(dict.fromkeys(blocks)), "a rule's order puts it outside its group's block"


def test_a_rule_that_ships_off_says_why() -> None:
    silent = [
        rule.name
        for rule in RULES.values()
        if rule.default_severity == "ignore"
        and not re.search(r"^Off by default\b", (RULE_DOCS / f"{rule.name}.md").read_text(), re.M)
    ]
    assert silent == []


@pytest.mark.parametrize("example", EXAMPLES, ids=[p.name for p in EXAMPLES])
def test_examples_are_rewritten(example: Path) -> None:
    config, _, config_file = _core.find_config(example.resolve()) or ({}, [], None)
    config_dir = config_file.parent if config_file else None
    schema = config.get("schema")
    settings = Settings(
        dialect=config.get("dialect", "postgres"),
        schema_sql=(config_dir / schema).read_text() if config_dir and schema else None,
        import_style=config.get("import-style"),
    )
    for path in sorted(example.glob("*.py")):
        source = path.read_text()
        assert rewrite_source(source, settings) == source, f"{path}: run sqlty rewrite"
        stale = [d for d in check_source(source, settings) if str(d["rule"]).startswith("stale-")]
        assert not stale, f"{path}: {stale}"


MARKDOWN = sorted(
    {*ROOT.glob("*.md"), *ROOT.glob(".github/*.md"), *ROOT.glob("skills/*/SKILL.md")}
    | {*ROOT.glob("docs/**/*.md"), *ROOT.glob("examples/*/README.md")}
)


SITE_PAGES = sorted(ROOT.glob("docs/**/*.md"))


@pytest.mark.parametrize("page", SITE_PAGES, ids=[str(p.relative_to(ROOT)) for p in SITE_PAGES])
def test_page_fits_search_results(page: Path) -> None:
    text = page.read_text()
    meta = yaml.safe_load(text.split("---\n", 2)[1]) if text.startswith("---\n") else {}
    heading = meta.get("title") or re.search(r"^# (.+)$", text, re.M)[1]
    if page.parent == RULE_DOCS:
        breaking = meta["origin"] == "Migration"
        command = "sqlty breaking migration" if breaking else "sqlty check"
        title = f"{heading} rule - SQLTy"
        description = (
            f"{heading}: {meta['summary']}. A {command} rule that reports an error by default."
        )
    else:
        title = (
            "SQLTy: type checker and linter for raw SQL"
            if page.name == "index.md" and page.parent.name == "docs"
            else f"{heading} - SQLTy"
        )
        description = meta["description"]
    assert len(title) <= 60
    assert 25 <= len(description) <= 160


def test_home_heading_is_text() -> None:
    heading = re.search(r"^# (.+?)(?: \{.*\})?$", (ROOT / "docs/index.md").read_text(), re.M)[1]
    assert heading == "SQLTy: type checker and linter for raw SQL"


@pytest.mark.parametrize("page", MARKDOWN, ids=[str(p.relative_to(ROOT)) for p in MARKDOWN])
def test_links(page: Path) -> None:
    prose = re.sub(r"^(`{3,}).*?^\1", "", page.read_text(), flags=re.M | re.S)
    prose = re.sub(r"`[^`\n]*`", "", prose)
    links = re.findall(r"\]\(([^)#\s]+)(?:#[^)]*)?\)", prose)
    relative = [link for link in links if not re.match(r"[a-z][a-z0-9+.-]*:", link)]
    broken = [link for link in relative if not (page.parent / link).exists()]
    assert not broken


@pytest.mark.parametrize(
    "skill", sorted(ROOT.glob("skills/*/SKILL.md")), ids=lambda p: p.parent.name
)
def test_agent_skill_frontmatter(skill: Path) -> None:
    text = skill.read_text()
    assert text.startswith("---\n"), skill
    _, front, body = text.split("---\n", 2)
    meta = yaml.safe_load(front)
    assert meta["name"] == skill.parent.name
    assert re.fullmatch(r"[a-z0-9]+(-[a-z0-9]+)*", meta["name"]) and len(meta["name"]) <= 64
    assert 0 < len(meta["description"]) <= 1024
    assert body.count("\n") <= 500
    commands = set(re.findall(r"`sqlty (\w+)", text))
    assert commands <= {
        "rewrite",
        "strip",
        "check",
        "breaking",
        "format",
        "rule",
        "skill",
        "server",
        "version",
    }, commands


def test_skills_table_lists_every_skill() -> None:
    page = (ROOT / "docs" / "recipes" / "agents.md").read_text()
    table = page.split("<!-- skills-table -->")[1].split("<!-- /skills-table -->")[0]
    listed = re.findall(r"^\| `([a-z0-9-]+)` \|", table, re.M)
    assert listed == sorted(p.parent.name for p in ROOT.glob("skills/*/SKILL.md"))


def test_agent_skills_are_compiled_in() -> None:
    from sqlty._core import skills

    files = {
        p.relative_to(ROOT / "skills").as_posix(): p.read_text()
        for p in ROOT.glob("skills/**/*")
        if p.is_file()
    }
    assert dict(skills()) == files, "rebuild the extension: maturin develop"


@pytest.mark.parametrize(
    "manifest",
    [
        ".claude-plugin/plugin.json",
        ".claude-plugin/marketplace.json",
        ".codex-plugin/plugin.json",
        ".cursor-plugin/plugin.json",
    ],
)
def test_plugin_manifests(manifest: str) -> None:
    import json
    import tomllib

    version = tomllib.loads((ROOT / "rust" / "Cargo.toml").read_text())["workspace"]["package"][
        "version"
    ]
    data = json.loads((ROOT / manifest).read_text())
    plugins = data.get("plugins", [data])
    assert [plugin["version"] for plugin in plugins] == [version]
    assert [plugin["name"] for plugin in plugins] == ["sqlty"]
    if "plugins" in data:
        assert data["metadata"]["version"] == version
        assert plugins[0]["source"] == "./"
    elif not manifest.startswith(".claude-plugin"):
        assert data["skills"] == "./skills/"


def test_every_place_has_the_release_version() -> None:
    found = subprocess.run(
        [sys.executable, ROOT / "scripts" / "bump_version.py", "--check"],
        capture_output=True,
        text=True,
    )
    assert found.returncode == 0, f"run `scripts/bump_version.py VERSION`:\n{found.stderr}"


COMPARISONS = [ROOT / "docs" / "alternatives.md", *sorted((ROOT / "docs").glob("vs-*.md"))]


@pytest.mark.parametrize("page", COMPARISONS, ids=lambda p: p.stem)
def test_comparison_page_is_verified_and_has_search_metadata(page: Path) -> None:
    cargo = tomllib.loads((ROOT / "rust" / "Cargo.toml").read_text())
    text = page.read_text()
    meta = yaml.safe_load(text.split("---\n", 2)[1])
    assert meta["verified"] == cargo["workspace"]["package"]["version"], (
        "see the release skill: re-verify the page"
    )
    assert meta["keywords"]
    assert page.name == "alternatives.md" or "\n## Common questions\n\n### " in text


def test_bump_version_writes_every_place(tmp_path: Path) -> None:
    places = {
        "rust/Cargo.toml": 11,
        "rust/fuzz/Cargo.toml": 4,
        "rust/Cargo.lock": 14,
        ".claude-plugin/plugin.json": 1,
        ".claude-plugin/marketplace.json": 2,
        ".codex-plugin/plugin.json": 1,
        ".cursor-plugin/plugin.json": 1,
        "docs/recipes/ci.md": 1,
        "docs/recipes/go.md": 2,
        "go/action.yml": 1,
        "skills/sqlty-ci/SKILL.md": 1,
        "npm/sqlty/package.json": 7,
        "npm/wasm/package.json": 1,
        "editors/vscode/package-lock.json": 1,
        "npm/wasm/example/package-lock.json": 1,
        "npm/eslint-plugin/package.json": 2,
        "npm/package-lock.json": 3,
    }
    for place in ["scripts/bump_version.py", *places]:
        (tmp_path / place).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / place).write_bytes((ROOT / place).read_bytes())

    def run(*args: str) -> subprocess.CompletedProcess[str]:
        script = tmp_path / "scripts" / "bump_version.py"
        return subprocess.run([sys.executable, script, *args], capture_output=True, text=True)

    old = {place: (tmp_path / place).read_text() for place in places}
    assert run("v9.8.7rc1", "--dry-run").returncode == 0
    assert all((tmp_path / place).read_text() == text for place, text in old.items())

    assert run("v9.8.7rc1").returncode == 0
    for place, count in places.items():
        lines = zip(
            old[place].splitlines(), (tmp_path / place).read_text().splitlines(), strict=True
        )
        changed = [(before, after) for before, after in lines if before != after]
        assert len(changed) == count, place
        assert all(re.sub(r"\d+\.\d+\.\d+", "9.8.7rc1", b) == a for b, a in changed), place
    assert run("--check").returncode == 0

    (tmp_path / "docs/recipes/ci.md").write_text(old["docs/recipes/ci.md"])
    drifted = run("--check")
    assert drifted.returncode == 1
    assert drifted.stderr == "docs/recipes/ci.md: disagrees with rust/Cargo.toml\n"


def test_rule_docs_link_to_the_site(capsys: pytest.CaptureFixture[str]) -> None:
    from sqlty._core import cli

    docs_url = tomllib.loads((ROOT / "zensical.toml").read_text())["project"]["site_url"]
    checked = 0

    for name in RULES:
        assert cli(["sqlty", "rule", name]) == 0
        for target in re.findall(r"\]\(([^)\s]+)\)", capsys.readouterr().out):
            assert not target.endswith(".md") and ".md#" not in target, (name, target)
            if target.startswith(docs_url):
                page = target.removeprefix(docs_url).partition("#")[0].rstrip("/")
                assert (ROOT / "docs" / f"{page}.md").exists(), (name, target)
                checked += 1
    assert checked
