#include <string>
#include <vector>
extern "C" int from_cxx(int n) {
	std::vector<std::string> v(n, "ab");
	std::string s;
	for (auto &x : v) s += x;
	try { throw (int)s.size(); } catch (int i) { return i; }
}
