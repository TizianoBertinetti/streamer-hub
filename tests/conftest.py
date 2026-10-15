"""El código de la app está en `app/`: se suma al camino de imports para todos los tests."""
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "app"))
