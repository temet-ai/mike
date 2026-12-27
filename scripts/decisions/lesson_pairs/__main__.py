import sys
from pathlib import Path

if not __package__:
    # Run as a folder: python3 -B scripts/decisions/lesson_pairs
    sys.path[0] = str(Path(__file__).resolve().parent.parent)

from lesson_pairs.compare import main

sys.exit(main())
