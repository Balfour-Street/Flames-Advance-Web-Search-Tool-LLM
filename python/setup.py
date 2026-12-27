from pathlib import Path
from setuptools import setup

here = Path(__file__).resolve().parent
bundled = (here / "flames_search" / "flames.exe").is_file()
setup(
    name="flames-search", version="0.3.3", python_requires=">=3.10",
    author="Balfour Street", license="Flames Personal Use License 1.0 - Private, noncommercial personal use only",
    description="Local Flames search client with dated passages and MCP stdio",
    url="https://github.com/Balfour-Street/Flames-Advance-Web-Search-Tool-LLM",
    packages=["flames_search"],
    package_data={"flames_search": ["flames.exe", "Third-party-notices.zip"]} if bundled else {},
    options={"bdist_wheel": {"plat_name": "win_amd64"}} if bundled else {},
    entry_points={"console_scripts": ["flames-mcp=flames_search:mcp"]},
)
