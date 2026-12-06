build_dir "build"

import_cmake "FlatBuffers", "git:https://github.com/google/flatbuffers"

# Execute this code before a build (only executed once per invocation)
pre "build" do
  flatbuffers = project("FlatBuffers")

  # Run an executable defined in the FlatBuffers CMake project.
  # This will build and run the executable
  # TODO: pre "clean" do -> remove .fbs file OR: cleanup(file)
  flatc = flatbuffers.target("flatc")
  flatc.run("--cpp", "MyFileFormat.fbs")
end

# TODO: clean list `clean file`
# pre "clean" do
#   File.delete("MyFileFormat_generated.h") if File.exist?("MyFileFormat_generated.h")
# end

Project(name: "MyFileFormat")

C::Executable(
  name: "MyFileFormat",
  language: :cpp,
  sources: "src/*.cpp",
  # `beaver list` to see all possible targets
  dependencies: ["FlatBuffers:flatbuffers"],
  cflags: ["-std=c++11"]
)
