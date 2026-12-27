"""Build a native wheel from the current host's matching Flames release."""
import platform
import sysconfig
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
import zipfile

src = Path(__file__).resolve().parent
binary = "flames.exe" if sys.platform=="win32" else "flames"
tag = sysconfig.get_platform().replace("-", "_").replace(".", "_")
if sys.platform=="darwin":
    major = int(platform.mac_ver()[0].split(".")[0])
    tag = f"macosx_{major}_0_{platform.machine()}"
out = src / "dist"
out.mkdir(exist_ok=True)
with TemporaryDirectory() as folder:
    temp = Path(folder)
    shutil.copy2(src / "setup.py", temp)
    shutil.copy2(src.parent / "LICENSE", temp)
    package = temp / "flames_search"
    package.mkdir()
    shutil.copy2(src / "flames_search" / "__init__.py", package)
    for name in (binary, "Third-party-notices.zip"):
        shutil.copy2(src.parent / name, package)
    subprocess.run([sys.executable, "setup.py", "bdist_wheel", "--plat-name", tag],
                   cwd=temp, check=True)
    wheel, = (temp / "dist").glob(f"*-{tag}.whl")
    with zipfile.ZipFile(wheel) as z:
        assert z.read("flames_search/"+binary) == (src.parent / binary).read_bytes()
        if sys.platform!="win32":
            assert (z.getinfo("flames_search/"+binary).external_attr >> 16) & 0o111
        assert z.testzip() is None
    print(shutil.copy2(wheel, out))
