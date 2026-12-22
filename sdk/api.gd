extends SceneTree

func _initialize():
	var sdk = load(OS.get_environment("SCLK_SDK"))
	var args = OS.get_cmdline_user_args()
	var target = args[0]
	var query = args[1]
	if target.is_empty():
		var matches = []
		for item in ClassDB.get_class_list():
			if item.findn(query) >= 0:
				matches.append(item)
		matches.sort()
		sdk.succeed(self, {"classes": matches})
		return
	if not ClassDB.class_exists(target):
		sdk.fail(self, "Unknown class %s. Try sclk api --search %s" % [target, target])
		return
	var own_only = query.is_empty()
	var properties = {}
	for prop in ClassDB.class_get_property_list(target, own_only):
		if prop.usage & (PROPERTY_USAGE_GROUP | PROPERTY_USAGE_SUBGROUP | PROPERTY_USAGE_CATEGORY):
			continue
		if String(prop.name).findn(query) >= 0:
			properties[prop.name] = _type(prop)
	var constants = {}
	for key in ClassDB.class_get_integer_constant_list(target, own_only):
		if key.findn(query) >= 0:
			constants[key] = ClassDB.class_get_integer_constant(target, key)
	sdk.succeed(self, {
		"class": target, "parent": ClassDB.get_parent_class(target),
		"instantiable": ClassDB.can_instantiate(target), "inherited": not own_only,
		"properties": properties, "constants": constants,
		"methods": _signatures(ClassDB.class_get_method_list(target, own_only), query),
		"signals": _signatures(ClassDB.class_get_signal_list(target, own_only), query),
	})

func _type(info):
	if info.class_name != &"":
		return String(info.class_name)
	if info.type == TYPE_NIL:
		return "Variant" if info.usage & PROPERTY_USAGE_NIL_IS_VARIANT else "void"
	return type_string(info.type)

func _signatures(items, query):
	var result = []
	for item in items:
		if String(item.name).findn(query) < 0:
			continue
		var params = []
		var defaults = item.get("default_args", [])
		for arg in item.args:
			var text = "%s: %s" % [arg.name, _type(arg)]
			var index = params.size() - item.args.size() + defaults.size()
			if index >= 0:
				text += " = " + var_to_str(defaults[index])
			params.append(text)
		if item.flags & METHOD_FLAG_VARARG:
			params.append("...")
		var signature = "%s(%s)" % [item.name, ", ".join(params)]
		if item.has("return"):
			signature += " -> " + _type(item["return"])
		result.append(signature)
	return result
