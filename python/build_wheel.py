"""Package a built Windows engine without placing binary files in the source tree."""
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
import zipfile

src = Path(__file__).resolve().parent
out = src / "dist"
out.mkdir(exist_ok=True)
with TemporaryDirectory() as folder:
    temp = Path(folder)
    shutil.copy2(src / "setup.py", temp)
    shutil.copy2(src.parent / "LICENSE", temp)
    package = temp / "flames_search"
    package.mkdir()
    shutil.copy2(src / "flames_search" / "__init__.py", package)
    for name in ("flames.exe", "Third-party-notices.zip"):
        shutil.copy2(src.parent / name, package)
    subprocess.run([sys.executable, "setup.py", "bdist_wheel", "--plat-name", "win_amd64"],
                   cwd=temp, check=True)
    wheel, = (temp / "dist").glob("*-win_amd64.whl")
    with zipfile.ZipFile(wheel) as z:
        assert z.read("flames_search/flames.exe") == (src.parent / "flames.exe").read_bytes()
        assert z.testzip() is None
    print(shutil.copy2(wheel, out))
