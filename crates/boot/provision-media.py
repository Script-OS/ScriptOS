"""Provision each workspace's FAT exchange volume and its raw Lore device once."""

import os
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory


def provision(directory, fatimg, source):
    names = ("disk.img", "disk-b.img", "lore-a.img", "lore-b.img")
    missing = [name for name in names if not (directory / name).is_file()]
    if not missing:
        return
    with TemporaryDirectory(dir=directory) as staging:
        root = Path(staging)
        seed = None
        for name in missing:
            image = root / name
            if name.startswith("disk"):
                if seed is None:
                    subprocess.run([fatimg, "--from-dir", str(source), str(image)],
                                   check=True, stdout=subprocess.DEVNULL)
                    seed = image
                else:
                    # Distinct writable volumes, copied before either becomes visible.
                    shutil.copyfile(seed, image)
            else:
                with image.open("xb") as volume:
                    volume.truncate(32 * 1024 * 1024)
        for name in missing:
            dest = directory / name
            try:
                os.link(root / name, dest)
            except FileExistsError:
                if not dest.is_file():
                    raise


if __name__ == "__main__":
    provision(Path(sys.argv[1]), sys.argv[2], Path(sys.argv[3]))
