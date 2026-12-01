build_dir "build"

puts "build dir: #{build_dir}"

# TODO: replace pre "clean" with add_clean_list

# Run before building
pre "build" do
  puts "Generating header..."
  generated_dir = File.join(build_dir, "generated")
  Dir.mkdir(generated_dir) unless Dir.exist?(generated_dir)
  File.write(File.join(generated_dir, "generated.h"), "#define TEXT_MACRO \"I AM GENERATED\"")
end

post "build" do
  puts "I can also run after a phase!"
end

Project(name: "MyProject")

C::Executable(
  name: "ExeUsingGeneratedFile",
  sources: "main.c",
  headers: { private: File.join(build_dir, "generated") },
)
