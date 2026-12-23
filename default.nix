{
  pkgs ? import <nixpkgs> { },
  lib ? pkgs.lib,
}:

pkgs.rustPlatform.buildRustPackage (finalAttrs: {
  pname = "sages";
  version = "0.3.1";

  src = pkgs.fetchFromGitHub {
    owner = "mlm-games";
    repo = "sages";
    tag = "v${finalAttrs.version}";
    hash = "sha256-VDkhcbGiG5BHxvhHnrc19zQGe11MGYdu8yfx8MzCHNk=";
  };

  cargoHash = "sha256-6oWq41QoqHxgFVnEikXz7VVGsNUEA97kaz9cVoNtHZE=";

  cargoBuildFlags = [
    "-p"
    "sages"
    "--bin"
    "sages-desktop"
  ];

  nativeBuildInputs = [ pkgs.pkg-config ];

  buildInputs = [
    pkgs.alsa-lib
    pkgs.udev
    pkgs.glib
    pkgs.fontconfig
    pkgs.freetype
    pkgs.libxkbcommon
    pkgs.wayland
    pkgs.xorg.libX11
    pkgs.xorg.libxcb
    pkgs.xorg.libXi
    pkgs.xorg.libXinerama
    pkgs.xorg.libXrandr
    pkgs.xorg.libXcursor
  ];

  doCheck = false;

  meta = {
    description = "A Matrix chat client for desktop, Android and the web";
    homepage = "https://github.com/mlm-games/sages";
    license = lib.licenses.agpl3Only;
    mainProgram = "sages-desktop";
    platforms = lib.platforms.linux;
  };
})
